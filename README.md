# Modpack Manager

Install and update **TerraFirmaGreg** for Minecraft or **Portraits & Logistics** for Stardew Valley on Windows and Linux. Keep multiple installations in one library, review changes before applying them, and create restore points for your mods.

[Download Manager](https://github.com/UpperMoon0/Modpack-Manager/releases) · [Check the current signed release](https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json) · [Upgrade an existing installation](docs/UPGRADING.md)

## Install Manager

Choose the release whose tag matches the `version` in the [updater feed](https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json). GitHub may label it **Pre-release** because its **Latest** shortcut is reserved for older clients. Use the installer for your platform from the matching release.

| Platform | Download | How to install |
| --- | --- | --- |
| Windows x64 | Setup EXE or MSI | Run one installer. For upgrades, keep the existing installation location. |
| Linux x86_64, Debian 13 or equivalent | AppImage | Make the file executable and run it from a writable folder. If FUSE is unavailable, use `--appimage-extract-and-run`. |
| Debian-based Linux x86_64 | DEB | Run `sudo apt install ./<downloaded-file>.deb` and open Manager from the application menu. |

The release includes checksums for each platform. See [verification and signing](CODE_SIGNING.md) for details. To update Manager itself, open **Settings → Check for app updates**. For a DEB installation, install the newer package.

## Add a pack

Open **Library → Add pack**, then choose the game. You can also select **Add to library** directly on an available pack. Close the game before changing files. Downloads require an internet connection.

| Game | Install new pack | Use existing installation |
| --- | --- | --- |
| Minecraft | Select a parent folder for a new TerraFirmaGreg instance. | Select the playable instance’s game folder, usually `.minecraft` or `minecraft`. |
| Stardew Valley | Select the installed desktop game folder. Manager adds the pack and installs SMAPI if needed. | Select the game folder to check and link it without changing game files. |

If Manager detects a suitable folder, select it or choose **Browse**. Check the destination and the proposed changes before installing.

### Minecraft · TerraFirmaGreg

For the shortest setup, choose Prism Launcher’s default `instances` directory as the parent. Manager creates a separate instance folder with a unique name. Restart Prism to discover it. Use **Play** for supported Prism installations. Prism handles Java and your Minecraft account.

For another destination, open Prism’s **Add Instance → Import** and select the ZIP shown after installation. **Import creates a second copy.** Link the imported game folder in Manager so updates reach the instance you play. If you use CurseForge or another launcher, link its game folder and launch from that application.

An existing TFG folder normally contains `mods`, `config` and `kubejs`. Select the folder containing those directories. If Manager rejects the installation, see [TFG compatibility and repair](docs/TFG_COMPATIBILITY.md).

### Stardew Valley · Portraits & Logistics

Choose the folder containing `Stardew Valley.dll`. Manager checks the game and SMAPI, then compares your installed mods with the current stable pack. New mods appear in the review automatically. Manager lists retired pack mods before you apply an update. Matching folders and settings move to the backup outside Mods. If a retired copy differs from a known build, move it outside Mods for review and check again. Manager leaves unrelated mods in place. You can review missing or outdated components after linking an existing game.

Manager recognizes a single installed copy by its SMAPI ID even in a custom folder. For example, `Mods/Change Farm Caves 1.1.0/ChangeFarmCaves/manifest.json` works if the outer folder is just a container. If that outer folder also holds a DLL or config file, SMAPI stops there. Move the inner mod folder directly under `Mods`, keeping its settings, then check again. Disabled folders starting with a dot are not active installations.

Manager enables OhoDavi and disables its built-in Penny option so the separate portrait override can load. Use **Play** to start SMAPI. Windows users can copy the Steam launch option shown after setup. Manager leaves Steam settings unchanged. On Linux, setup supports the native Steam launcher. For an unrecognized custom launcher, install SMAPI with its official installer first.

## Update, repair and recover

- **Library** groups packs by game. Each available pack becomes an installation card once added. Use the filters and search box to narrow the library. Under **Details**, use **Overview** for versions, pending changes and folder controls. **Mods**, **Update history** and **Backups** each have their own view.
- **Review all updates** prepares a queue for the visible packs with updates. Review the files at the top of **Library**, remove any pack you want to skip, then choose **Apply updates**. Manager processes one pack at a time. Stopping the queue lets the current operation finish.
- If the files or release change after review, check again. For damaged installations, use **Repair pack** for TFG or **Check or repair** for Stardew Valley. **Activity** records results, errors and available backup locations.
- Before experimenting, close the game and create a snapshot under **Details → Backups**. Restoring replaces Minecraft’s `mods` and `config` folders or Stardew Valley’s `Mods` folder. Manager verifies the snapshot and saves a safety copy first. Minecraft snapshots require a matching TFG base.

**Back up worlds, saves and launcher settings separately.** Snapshots stay under `.modpack-manager` inside the installation. Automatic backups contain changed files for manual recovery. Keep a separate copy before moving or deleting the game folder.

## Servers and development

See the [server and contributor guide](docs/DEVELOPMENT.md) for the headless TFG installer, server patching, local builds and release checks. The [changelog](CHANGELOG.md) records changes between releases.
