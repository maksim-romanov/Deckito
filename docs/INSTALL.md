# Install

On the Deck, in Desktop Mode, run in a terminal:

```sh
curl -fsSL https://github.com/maksim-romanov/Deckito-LFG/releases/latest/download/install.sh | bash
```

The script downloads the [latest release](https://github.com/maksim-romanov/Deckito-LFG/releases/latest), checks it against its `.sha256` file and runs the installer inside. It installs the Decky plugin when `~/homebrew/plugins` exists. Run it again to update.

| Variable or argument | Effect |
|---|---|
| `VERSION=v0.1.0 curl … \| bash` | install that release |
| `… \| bash -s -- --layer-only` | skip the plugin |
| `… \| bash -s -- --with-plugin` | force the plugin |

The plugin also installs by hand: download `deckito-control.zip` from the release, then in Decky open Settings, Developer, Install Plugin from Zip. Release files carry build provenance: `gh attestation verify <file> --repo maksim-romanov/Deckito-LFG`.

The installer inside the archive checks the files against `SHA256SUMS` before it uses sudo, and refuses to run while a game with a profile is open.

Set the game's Steam launch option (the plugin has a toggle for it):

```
DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
```

`DISABLE_GAMESCOPE_WSI=1` is required, otherwise generated frames are lost. Keep the Steam frame limit at your target (60 or 90). Per-game options: [SETTINGS.md](SETTINGS.md).

## Uninstall and logs

```sh
./uninstall.sh [--purge]
./collect-logs.sh        # writes ~/deckito-report.tar.gz (home path and user name redacted), check it before sharing
```

`DECKFG_DISABLE=1` switches the layer off for one run. Logs are in `~/.local/state/deck-framegen/logs/<pid>/layer.log`.

After a SteamOS update re-check that the layer is still installed and the game still starts with it.
