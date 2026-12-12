"""Launch-option editing: adds or removes the Deckito arguments in a Steam launch-option string.

Pure string logic: no file or process access.
"""

import re
from typing import TypedDict


class LaunchAnalysis(TypedDict):
    """Whether the Deckito argument is set and whether the options can be edited safely."""

    enabled: bool
    editable: bool


LAUNCH_ARGUMENTS = ("DISABLE_GAMESCOPE_WSI=1", "DECKFG_ENABLE=1")


ENABLE_MARKER = "DECKFG_ENABLE=1"


COMMAND_TOKEN = "%command%"


PLAIN_ARGUMENT = re.compile(r"^[\w+=.,:/@%-]+$")


OPERATORS = set(";|&()<>`")


ENVIRONMENT_WORD = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=")


def _words(text: str) -> list[tuple[str, int, int]] | None:
    """Shell words as (value, start, end) with quotes removed from the value; None when the text is not safe to edit."""
    words: list[tuple[str, int, int]] = []
    index = 0
    while index < len(text):
        if text[index].isspace():
            index += 1
            continue
        start, value = index, ""
        while index < len(text) and not text[index].isspace():
            char = text[index]
            if char in OPERATORS or text.startswith("$(", index):
                return None
            if char in "'\"":
                close = text.find(char, index + 1)
                if close < 0:
                    return None
                quoted = text[index + 1 : close]
                if char == '"' and ("`" in quoted or "$(" in quoted):
                    return None
                value += quoted
                index = close + 1
            elif char == "\\":
                value += text[index + 1 : index + 2]
                index += 2
            else:
                value += char
                index += 1
        words.append((value, start, index))
    return words


def _command_index(text: str, words: list[tuple[str, int, int]]) -> int | None:
    """Index of the unquoted %command% word, if there is one."""
    for index, (_, start, end) in enumerate(words):
        if text[start:end] == COMMAND_TOKEN:
            return index
    return None


def _plain_arguments(text: str) -> bool:
    return all(PLAIN_ARGUMENT.match(word) for word in text.split())


def analyze_launch_option(options: str) -> LaunchAnalysis:
    """enabled: the Deckito argument is set; editable: it can be added or removed without guessing."""
    words = _words(options)
    if words is None:
        return {"enabled": ENABLE_MARKER in options.split(), "editable": False}
    occurrences = options.count(COMMAND_TOKEN)
    values = [value for value, _, _ in words]
    if occurrences == 0:
        return {"enabled": False, "editable": _plain_arguments(options)}
    command = _command_index(options, words)
    if occurrences != 1 or command is None:
        return {"enabled": ENABLE_MARKER in values, "editable": False}
    return {"enabled": ENABLE_MARKER in values[:command], "editable": True}


def launch_option_enabled(options: str) -> bool:
    """Whether the Deckito argument is set before %command%."""
    return analyze_launch_option(options)["enabled"]


def _missing_arguments(words: list[tuple[str, int, int]]) -> list[str]:
    """The Deckito arguments that none of the words already sets."""
    present = {value for value, _, _ in words}
    return [argument for argument in LAUNCH_ARGUMENTS if argument not in present]


def _with_command_token(current: str, words: list[tuple[str, int, int]]) -> str:
    """Options without %command%: the Deckito arguments and the token go after the leading environment words."""
    leading = 0
    while leading < len(words) and ENVIRONMENT_WORD.match(words[leading][0]):
        leading += 1
    environment = current[: words[leading - 1][2]] if leading else ""
    arguments = current[words[leading][1] :] if leading < len(words) else ""
    missing = _missing_arguments(words[:leading])
    return " ".join(part for part in (environment, *missing, COMMAND_TOKEN, arguments) if part)


def set_launch_option(options: str, *, enabled: bool) -> str | None:
    """Adds or removes only the Deckito arguments, leaving every other character as it was.

    None when the options are too complex to edit safely.
    """
    current = options.strip()
    if not analyze_launch_option(current)["editable"]:
        return None
    words = _words(current) or []
    command = _command_index(current, words)
    if command is None:
        return _with_command_token(current, words) if enabled else current
    if enabled:
        missing = _missing_arguments(words[:command])
        return current if not missing else f"{' '.join(missing)} {current}"
    result = current
    for value, start, end in reversed(words[:command]):
        if value in LAUNCH_ARGUMENTS:
            stop = end
            while stop < len(result) and result[stop].isspace():
                stop += 1
            result = result[:start] + result[stop:]
    result = result.strip()
    if result.startswith(COMMAND_TOKEN):
        rest = result[len(COMMAND_TOKEN) :]
        if not rest.strip() or (rest[:1].isspace() and _plain_arguments(rest)):
            return rest.strip()
    return result
