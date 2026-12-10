import asyncio

import decky

import framegen_profiles as profiles


class Plugin:
    async def get_state(self) -> dict:
        home = decky.DECKY_USER_HOME
        return await asyncio.to_thread(self._read_state, home)

    @staticmethod
    def _read_state(home: str) -> dict:
        installed = profiles.layer_installed(home)
        session = profiles.running_session(home)
        game = profiles.running_game()
        if session is None:
            return {"state": "unsupported" if game else "idle", "game": game, "enabled": False,
                    "overlay": False, "real_fps": None, "shown_fps": None, "layer_installed": installed}
        values = profiles.read_profile(session["profile"])
        rates = profiles.live_rates(session["log"])
        return {"state": "supported", "game": game or session["process"], "enabled": values.get("mode") == "present",
                "overlay": values.get("overlay") == "true",
                "real_fps": rates["real_fps"], "shown_fps": rates["shown_fps"], "layer_installed": installed}

    async def set_enabled(self, enabled: bool) -> None:
        session = profiles.running_session(decky.DECKY_USER_HOME)
        if session is None:
            raise RuntimeError("no supported game is running")
        profiles.write_value(session["profile"], "mode", "present" if enabled else "off")
        decky.logger.info(f"{session['process']}: generation {'on' if enabled else 'off'}")

    async def set_overlay(self, visible: bool) -> None:
        session = profiles.running_session(decky.DECKY_USER_HOME)
        if session is None:
            raise RuntimeError("no supported game is running")
        profiles.write_value(session["profile"], "overlay", "true" if visible else "false")

    async def analyze_launch_option(self, options: str) -> dict:
        return profiles.analyze_launch_option(options)

    async def change_launch_option(self, options: str, enabled: bool) -> str | None:
        if enabled and not profiles.layer_installed(decky.DECKY_USER_HOME):
            raise RuntimeError("deck-framegen layer is not installed; run install.sh first")
        return profiles.set_launch_option(options, enabled)

    async def _main(self):
        decky.logger.info("Frame Gen Control loaded")
