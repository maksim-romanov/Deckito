"""Decky plugin entry: exposes Deckito profile state and settings to the frontend.

It holds no logic of its own; the logic lives in `launch_options`, `layer_log`, `process_scan`
and `profile_files`.
"""

import asyncio

import decky
import launch_options
import layer_log
import process_scan
import profile_files


class Plugin:
    """Decky Loader backend: reads and writes Deckito LFG profiles and reports the layer state to the plugin UI."""

    async def get_state(self) -> dict[str, object]:
        home = decky.DECKY_USER_HOME
        return await asyncio.to_thread(self._read_state, home)

    @staticmethod
    def _read_state(home: str) -> dict[str, object]:
        installed = process_scan.layer_installed(home)
        session = process_scan.running_session(home)
        game = process_scan.running_game()
        if session is None:
            return {
                "state": "unsupported" if game is not None else "idle",
                "game": game,
                "factor": 0,
                "auto": False,
                "exact_fill": False,
                "target_fps": 90,
                "real_limit": 45,
                "overlay": False,
                "real_fps": None,
                "shown_fps": None,
                "hook_ms": None,
                "lost_percent": None,
                "started_factor": None,
                "auto_level": None,
                "layer_installed": installed,
            }
        values = profile_files.read_profile(session["profile"])
        rates = layer_log.live_rates(session["log"])
        return {
            "state": "supported",
            "game": game or session["process"],
            "factor": profile_files.factor_of(values),
            "auto": profile_files.auto_of(values),
            "exact_fill": values.get("exact_fill") == "true",
            "target_fps": profile_files.target_of(values),
            "real_limit": profile_files.real_limit_of(values),
            "overlay": values.get("overlay") == "true",
            "real_fps": rates["real_fps"],
            "shown_fps": rates["shown_fps"],
            **layer_log.live_details(session["log"]),
            "layer_installed": installed,
        }

    async def set_factor(self, factor: int) -> None:
        session = process_scan.running_session(decky.DECKY_USER_HOME)
        if session is None:
            msg = "no supported game is running"
            raise RuntimeError(msg)
        await asyncio.to_thread(profile_files.set_factor, session["profile"], factor)
        decky.logger.info(f"{session['process']}: frame generation {factor}x")

    async def set_auto(self, enabled: bool) -> None:
        await asyncio.to_thread(profile_files.set_auto, self._profile(), enabled=enabled)

    async def set_exact_fill(self, enabled: bool) -> None:
        await asyncio.to_thread(profile_files.set_exact_fill, self._profile(), enabled=enabled)

    async def set_target(self, fps: int) -> None:
        await asyncio.to_thread(profile_files.set_target, self._profile(), fps)

    async def set_real_limit(self, fps: int) -> None:
        await asyncio.to_thread(profile_files.set_real_limit, self._profile(), fps)

    @staticmethod
    def _profile() -> str:
        session = process_scan.running_session(decky.DECKY_USER_HOME)
        if session is None:
            msg = "no supported game is running"
            raise RuntimeError(msg)
        return session["profile"]

    async def set_overlay(self, visible: bool) -> None:
        session = process_scan.running_session(decky.DECKY_USER_HOME)
        if session is None:
            msg = "no supported game is running"
            raise RuntimeError(msg)
        await asyncio.to_thread(
            profile_files.write_value, session["profile"], "overlay", "true" if visible else "false"
        )

    async def analyze_launch_option(self, options: str) -> launch_options.LaunchAnalysis:
        return launch_options.analyze_launch_option(options)

    async def change_launch_option(self, options: str, enabled: bool) -> str | None:
        if enabled and not process_scan.layer_installed(decky.DECKY_USER_HOME):
            msg = "The Deckito layer is not installed; run install.sh first"
            raise RuntimeError(msg)
        return launch_options.set_launch_option(options, enabled=enabled)

    async def _main(self) -> None:
        decky.logger.info("Deckito loaded")
