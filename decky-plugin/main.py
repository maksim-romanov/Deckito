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
            return {
                "state": "unsupported" if game else "idle",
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
        values = profiles.read_profile(session["profile"])
        rates = profiles.live_rates(session["log"])
        return {
            "state": "supported",
            "game": game or session["process"],
            "factor": profiles.factor_of(values),
            "auto": profiles.auto_of(values),
            "exact_fill": values.get("exact_fill") == "true",
            "target_fps": profiles.target_of(values),
            "real_limit": profiles.real_limit_of(values),
            "overlay": values.get("overlay") == "true",
            "real_fps": rates["real_fps"],
            "shown_fps": rates["shown_fps"],
            **profiles.live_details(session["log"]),
            "layer_installed": installed,
        }

    async def set_factor(self, factor: int) -> None:
        session = profiles.running_session(decky.DECKY_USER_HOME)
        if session is None:
            raise RuntimeError("no supported game is running")
        await asyncio.to_thread(profiles.set_factor, session["profile"], factor)
        decky.logger.info(f"{session['process']}: frame generation {factor}x")

    async def set_auto(self, enabled: bool) -> None:
        await asyncio.to_thread(profiles.set_auto, self._profile(), enabled)

    async def set_exact_fill(self, enabled: bool) -> None:
        await asyncio.to_thread(profiles.set_exact_fill, self._profile(), enabled)

    async def set_target(self, fps: int) -> None:
        await asyncio.to_thread(profiles.set_target, self._profile(), fps)

    async def set_real_limit(self, fps: int) -> None:
        await asyncio.to_thread(profiles.set_real_limit, self._profile(), fps)

    @staticmethod
    def _profile() -> str:
        session = profiles.running_session(decky.DECKY_USER_HOME)
        if session is None:
            raise RuntimeError("no supported game is running")
        return session["profile"]

    async def set_overlay(self, visible: bool) -> None:
        session = profiles.running_session(decky.DECKY_USER_HOME)
        if session is None:
            raise RuntimeError("no supported game is running")
        await asyncio.to_thread(profiles.write_value, session["profile"], "overlay", "true" if visible else "false")

    async def analyze_launch_option(self, options: str) -> dict:
        return profiles.analyze_launch_option(options)

    async def change_launch_option(self, options: str, enabled: bool) -> str | None:
        if enabled and not profiles.layer_installed(decky.DECKY_USER_HOME):
            raise RuntimeError("The Deckito layer is not installed; run install.sh first")
        return profiles.set_launch_option(options, enabled)

    async def _main(self):
        decky.logger.info("Deckito loaded")
