import os

import decky

import framegen_profiles as profiles


class Plugin:
    def _path(self, game: str) -> str:
        if game not in profiles.list_games(decky.DECKY_USER_HOME):
            raise ValueError(f"unknown game profile {game}")
        return os.path.join(profiles.profiles_directory(decky.DECKY_USER_HOME), f"{game}.toml")

    async def get_state(self) -> dict:
        home = decky.DECKY_USER_HOME
        games = profiles.list_games(home)
        session = profiles.running_session(home)
        active = None
        rates = {"real_fps": None, "shown_fps": None}
        if session:
            candidate = os.path.splitext(os.path.basename(session["profile"]))[0]
            if candidate in games:
                active = candidate
            rates = profiles.live_rates(session["log"])
        return {
            "games": games,
            "running": active,
            "process": session["process"] if session else None,
            "rates": rates,
            "profiles": {game: profiles.read_profile(self._path(game)) for game in games},
        }

    async def set_value(self, game: str, key: str, value: str) -> None:
        profiles.write_value(self._path(game), key, value)
        decky.logger.info(f"{game}: {key} = {value}")

    async def _main(self):
        decky.logger.info("Frame Gen Control loaded")

    async def _unload(self):
        pass
