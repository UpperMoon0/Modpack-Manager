# Modpack Manager

## Managing packs in 2.0

Use **Discover** or **Add pack** to choose a game. Minecraft supports a new TFG installation or linking an existing instance. For Stardew Valley, select the installed game folder and review the proposed SMAPI and mod changes. You can browse manually if detection misses your folder.

**My packs** groups installations by game. Search or filter the library, then open **Details** to see mods, pending changes and local history. **Play** uses SMAPI for Stardew Valley or Prism Launcher for Minecraft instances in its default instances folder. Use the original launcher for other Minecraft instances.

In **Downloads**, review proposed updates before starting the queue. Updates run one at a time. Stopping the queue lets the current operation finish. **Activity** keeps a searchable record of operations.

Close the game before restoring a backup. Manual snapshots cover Minecraft `mods` and `config` or Stardew Valley `Mods`. Restoring replaces those folders and creates a safety snapshot first. Keep separate backups of saves and game files. Automatic backups of changed files are available for manual recovery.

## Stardew Valley

Select **My packs → Add pack → Stardew Valley → Install new pack**. Choose the installed desktop game folder. Manager downloads the verified stable pack automatically, including Content Patcher, OhoDavi portraits, the Penny override and Simple Logistics. It checks the installed game version and compares SMAPI with the official installer, which is cached in memory for the session. It installs missing components and repairs damaged files. Internet access is required.

Configured builds receive the HTTPS service address through `MODPACK_MANAGER_STARDEW_BROKER` at compile time. The service issues short-lived archive tickets. No GitHub or vault credentials are required on the player’s computer.

Close the game before applying changes. Existing mod settings are preserved except for enabling OhoDavi and disabling its Penny option so the override can load. Backups are stored in `.modpack-manager` under the game folder. Launch through SMAPI. Steam launch options are shown after setup on Windows. The Manager does not edit Steam settings.

Linux setup supports the native Steam launcher. For an unrecognized custom launcher, install SMAPI using its official installer before adding the pack.

Choose **Stardew Valley → Use existing installation** to review and link your game folder without changing any game files. If files are missing or outdated, choose **Review changes** from My packs when you’re ready to install them.

Minecraft and Stardew Valley installations have separate library entries, release checks and pack histories.

## Shared TFG release contract (1.0.19)

Install new, update, repair and the CLI resolve the same stable pointer and
immutable tag, including its Pakku launcher metadata. New TFG base versions
using the supported Minecraft 1.20.1 / Forge 47.4.13 runtime need no application
release or hardcoded base-version entry. Unsupported runtime changes and
mismatched base markers fail closed in both paths. Fresh Prism exports include
the exact release version in their filename; an already-converged installation
with stale Manager state can record the current release without replacing files.

Use the newest signed new-key release from [the release list](https://github.com/UpperMoon0/Modpack-Manager/releases).
GitHub's default Latest entry remains the legacy 1.0.14 build for old-key updater
compatibility. Current installs check the [new-key feed](https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json).

## Release verification (1.0.18)

The signed updater release validator now requires all six platform entries,
including Windows NSIS and Debian packages. It checks the four installer
identities, exact signed filename/version comments, signature asset hashes and
sizes, and the complete hosted checksum/CLI inventory. Actual cryptographic
verification of installer bytes remains the responsibility of the protected
Jenkins publisher and Tauri updater. Existing installations and settings are
unchanged.

## Core repair (1.0.11)

Missing or modified managed core JARs can be repaired after a completed base
migration when the marker and recorded Manager installation match. Failed pack
checks show **Check unavailable** and can be retried.

## Pack card updates (1.0.10)

When a pack has pending changes, its card shows **Update pack** (or **Repair
pack** for an already-installed version), the checked version and a reminder to
close Minecraft. Start the update directly from the card; progress and results
use the same transfer bar and Activity history as the Details page. Buttons are
disabled during checks and other operations. **Check for updates** returns once
the installation is current; **Details** remains available throughout.

## Navigation

**My packs** groups installations by game and shows each pack’s update status. Existing users' selected folder is carried into the library automatically.
Under **Add pack**, choose **Minecraft** or **Stardew Valley**, then **Install new pack** or **Use existing installation**.
Both games validate folders before adding them. Select **Details** for Overview, searchable Mods, and Update history.
For Minecraft, use **Change folder** in the card menu. For Stardew Valley, choose a different folder when reviewing the pack.

**Activity** retains the most recent 200 completed actions and failures, including
recovery backup locations. History starts when using this version; a pack's existing
last-installed version/time is also shown from the backend state. Pack lists and
history are stored locally on this device. Checks and update actions are scoped to
the selected installation, even if other checks finish later.

**Settings** holds Manager version and application updates. Available app updates
produce a compact notification; an application restart is blocked during pack
installation/update. A bottom progress bar stays visible when navigating during
an operation. Fresh installation can continue in the background; its launcher
handoff remains available in Activity. Play opens supported instances through Prism Launcher.


## Fresh client installation (1.0.8)

From **My packs**, choose **Add pack → Minecraft → Install new pack**. Choose an existing parent
folder, review the version and location, then **Install pack**. The app resolves
the latest approved fork release and downloads its complete client base plus all
pinned upstream and custom mods. No preinstalled TFG pack, CurseForge app or
CurseForge API key is required.

The installation includes `instance.cfg`, `mmc-pack.json`, `.minecraft` and
`TFG-NsTut-<release-version>-Prism.zip`. In [Prism Launcher](https://prismlauncher.org/wiki/help-pages/zip-import/),
choose **Add Instance > Import** and select that ZIP. Prism handles the Minecraft
1.20.1 / Forge 47.4.13 runtime, Java 17 and Minecraft account login. This feature
installs the pack; it does not replace the game launcher or manage credentials.
Alternatively, select Prism's `instances` directory as the parent folder and
restart Prism to discover the prepared instance directly. For future updates,
select the actual playable instance's `.minecraft` folder in Manager. Importing
the ZIP creates a separate copy, so reselect that imported folder after import.

Installation downloads and extraction happen in private staging beside the
destination. Existing files are never overwritten; the destination is checked
again after downloads. Hash failures or overlay failures leave it untouched,
and temporary staging is cleaned up on normal failure. A process/OS crash can
leave a `.tfg-install-*` temporary folder; the selected destination is not
published until completion. Allow disk space for downloaded artifacts, unpacked
pack files and the import ZIP. Staging cache and backups are discarded after
success; the ZIP excludes caches, locks and backups while retaining update state.
Managed fresh installs support new fork bases automatically when their immutable
Pakku lockfile and complete-base marker match the supported runtime. Direct
legacy standalone manifests without launcher metadata retain historical compatibility only.

The CLI provides the same client installation flow:

```sh
modpackctl install --tfg --root /path/to/new-instance --dry-run --json
modpackctl install --tfg --root /path/to/new-instance --json
```


## Automatic TFG base upgrades

Version 1.0.8 also upgrades an installed TFG 0.13.10 pack to the complete 0.13.12
base before applying the custom overlay. Update Manager first, close Minecraft,
then use the normal TFG update. The update verifies the source base and every
download, backs up changed files, removes known obsolete upstream files, preserves
worlds, identity data and custom files, and carries modified TOML/JSON settings into
the new defaults. Unsupported modified config formats are retained. A failed update
restores the original files; an interrupted migration can resume. The completion
marker is committed only after all upstream mods and overlay operations succeed.
If the core JAR later goes missing or changes, a matching completion marker and
recorded Manager installation allow the normal update check to offer a verified
core repair without repeating the base migration.

GitHub transport and temporary server failures use bounded download retries.

A Tauri, React and Rust app for managing Minecraft and Stardew Valley modpacks.

## TFG managed profile

For existing TFG installations, choose the Minecraft game folder. TFG policy is authored in the UpperMoon0/TFG-Modern-Fork fork. Modpack Manager reads the nstut/stable release pointer, cross-checks it against release.json stored in the immutable tag, then consumes that tag's generated manifest and managed-mod metadata.

Run `npm run test:release` when changing desktop release metadata. It checks
that the updater manifest names the expected installers and signing key.

Managed mods:

| Mod | Source | Client | Server |
| --- | --- | :---: | :---: |
| Economy | GitHub ? UpperMoon0/Economy | yes | yes |
| OpenUI MC | GitHub ? UpperMoon0/OpenUI-MC | yes | no |
| Create: Precise Controls | GitHub ? UpperMoon0/Create-Precise-Controls | yes | no |
| Simply Screens | GitHub ? UpperMoon0/Simply-Screens | yes | yes |
| Simply Speakers | GitHub ? UpperMoon0/Simply-Speakers | yes | yes |
| Create Horse Power - CE | GitHub ? UpperMoon0/CreateHorsePower-CE | yes | yes |
| Building Gadgets Extra | GitHub ? UpperMoon0/Building-Gadgets-Extra | yes | yes |
| Create: Extra Gauges | Modrinth ? extra-gauges | yes | yes |
| Perfomant Boom | GitHub → UpperMoon0/Perfomant-Boom | yes | yes |
| Celestial Nail | GitHub → UpperMoon0/Celestial-Nail | yes | yes |
| Perfomant Boom | GitHub ? UpperMoon0/Perfomant-Boom | yes | yes |
| Celestial Nail | GitHub ? UpperMoon0/Celestial-Nail | yes | yes |

Managed mod versions and exact Forge 1.20.1 artifact hashes are pinned in the TFG fork. Updating a managed mod is an explicit fork commit, so upstream-pack merges and mod-version changes are reviewed together instead of being resolved implicitly at runtime.

All managed artifacts are selected and hashed in the fork. Modpack Manager verifies those pinned SHA-256 values before modifying an installation.

### Replacement behavior

Before installing a managed release, the patch removes matching older JARs.

Important special cases:

- `mods/createhorsepower-*.jar` is removed before Create Horse Power - CE is installed. This removes both the original Create Horse Power mod and previous CE builds.
- TFG Core intentionally redirects Forge `SERVER` configs to the game-level `defaultconfigs/` directory. For Create Horse Power - CE, `defaultconfigs/createhorsepower-server.toml` is therefore the authoritative live TFG config; the managed profile does not patch `world/serverconfig/` copies.
- OpenUI and Create: Precise Controls are installed on clients only. On the server, stale `openui-mc-*.jar` and `create-precise-controls-*.jar` copies are removed and no replacement is installed.
- historical filename variants for Simply Screens, Simply Speakers and Building Gadgets Extra are also cleaned up.

The TFG folder must contain:

    mods/
    config/
    kubejs/

This prevents selecting an unrelated Minecraft instance accidentally.

## Linux desktop

Linux desktop builds target **x86_64**, using Debian 13 or equivalent as the library baseline. Releases provide an **AppImage** and a **Debian package** alongside the Windows installers and Linux server CLI.

Download the Linux installer from [GitHub Releases](https://github.com/UpperMoon0/Modpack-Manager/releases). Check it against `SHA256SUMS-linux.txt` in the same release.

For the AppImage, make the downloaded file executable and launch it:

    chmod +x ./Modpack.Manager_*.AppImage
    ./Modpack.Manager_*.AppImage

If your system cannot mount AppImages through FUSE, launch with `--appimage-extract-and-run` instead. Keep the AppImage in a folder you can write to; signed in-app updates replace that file.

For Debian/Ubuntu, install the downloaded `.deb` with `sudo apt install ./<downloaded-file>.deb` and open **Modpack Manager** from your application menu. The package manager installs its WebKitGTK/GTK runtime dependencies. Update Debian installations by installing a newer `.deb`; Tauri's Linux in-app updater is supported for AppImage installations.

Use **Browse** to select the TFG instance's `.minecraft` directory, including for Prism Launcher installations. The desktop patch workflow is the same on both operating systems.

## Desktop flow

1. Enter or browse to the TFG game directory.
2. Modpack Manager loads the pinned generated overlay and managed-mod metadata from the NsTut TFG fork.
3. Review the exact managed mod versions and the live filesystem diff against the desired patch state. Already-correct managed files are omitted from the diff.
4. Click **Apply TFG managed changes**.
5. All referenced artifacts are verified before any filesystem mutation.
6. Old managed JARs are backed up and removed.
7. Current managed JARs are installed.
8. If a later operation fails, touched paths are rolled back.

The client rechecks the fork release pointer while open. Publishing a compatible TFG overlay only requires creating a new immutable fork tag and promoting nstut/stable; it does not require a Modpack Manager rebuild. CI and release validation run scripts/check-tfg-promotion.sh against the promoted tag so Manager does not duplicate fork policy in hard-coded mod counts or config assertions.

## Server flow

The server CLI uses the same fork-generated TFG profile:

    modpackctl plan --tfg --target server --root /srv/tfg
    modpackctl apply --tfg --target server --root /srv/tfg

The wrapper defaults to the TFG profile:

    ./scripts/patch-server.sh /srv/tfg

Preview the live server-state diff without applying anything:

    DRY_RUN=1 ./scripts/patch-server.sh /srv/tfg

The normal server wrapper prints the same live diff immediately before applying it.

`PATCH_CHANNEL` and `PATCH_MANIFEST` remain available as generic overrides for other patch sets.

The candidate TFG overlay updates outdated custom mods to their newest compatible stable Forge 1.20.1 releases. It sets `online-mode=false` on servers through a property patch that preserves other server settings, and sets Simply Speakers `maxUploadSize=104857600` (100 MiB) on clients and servers. These pack policies take effect after the companion TFG fork release is reviewed, tagged, and promoted to `nstut/stable`.

## Generic patch engine

The shared Rust `patch-core` still supports declarative manifests and stable remote channels.

Supported operations:

- `removeMatching`
- `installFile`
- `extractZip`
- `writeText`
- `patchProperties`
- `patchToml`
- `patchYaml`
- `patchSnbt`

Safety guarantees include:

- SHA-256 verification before modification;
- absolute-path and parent-traversal rejection;
- ZIP traversal and ZIP symlink rejection;
- symlink-safe destination handling;
- per-installation locking;
- backups under `.modpack-manager/backups`;
- automatic rollback after a failed later operation;
- live pre-patch diffing for managed files, text, TOML, YAML and SNBT scalar overlays;
- no-op skipping so already-correct managed files are not rewritten;
- separate client and server patch state.

## Modpack Manager self-update

The app uses the Tauri updater against:

    https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json

The historical v1.0.14 release uses its separate legacy-key endpoint.

It checks on launch and every six hours. Application updates are presented in a global app-update area, separate from the selected TFG installation. When a newer signed release is detected, an in-app notification offers a one-click install-and-restart action. Silent automatic checks degrade quietly on transient network failures; manual checks report errors in the application panel.

Updater releases are signed. Release CI requires:

- `TAURI_SIGNING_PRIVATE_KEY`
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`

The public verification key is embedded in `src-tauri/tauri.conf.json`; the private key is never committed.

Windows Authenticode signing is optional and independent from updater signing. When both `WINDOWS_CERTIFICATE` and `WINDOWS_CERTIFICATE_PASSWORD` are configured, release CI validates the trusted Code Signing certificate and verifies the generated EXE/MSI signatures before publication. Without those secrets, Windows installers are published without Authenticode while Tauri updater signing remains mandatory. SHA-256 checksums are published in either case. See [CODE_SIGNING.md](CODE_SIGNING.md).

## Development

Frontend:

    npm install
    npm test
    npm run test:release
    npm run build

Rust:

    cargo test -p patch-core -p modpackctl
    cargo clippy -p patch-core -p modpackctl --all-targets -- -D warnings

Native Windows app:

    npm run tauri build -- --debug

Native Linux app (Debian 13 or equivalent, with Rust and Node.js installed):

    sudo apt-get update
    sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
      libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf
    npm run tauri:linux -- --debug

Linux bundle targets are configured in `src-tauri/tauri.linux.conf.json`. CI builds real Windows installers plus Linux AppImage and Debian packages, and uploads Linux debug installers for PR testing. Release CI signs the AppImage updater with the same key used on Windows, verifies both platforms are present in `latest.json`, and publishes only after all installers, checksums, and the server CLI have uploaded successfully.

## Repository layout

    crates/patch-core/   pinned TFG fork-manifest resolver + generic patch/channel/backup/rollback engine
    crates/modpackctl/   server/headless CLI
    src/                 React + TypeScript TFG UI and app updater
    src-tauri/           Tauri commands and updater plugins
    scripts/             server wrapper + release helpers
    examples/            generic channel/manifest examples


Fresh-install compatibility is a release requirement. Manager CI and release
validation run `install --tfg --dry-run` against the promoted immutable pack and
compare Minecraft/Forge versions with its `pakku-lock.json`, in addition to the
client/server update checks. A new base must pass this check before Manager is
published. Pack promotion must also pass the corresponding check with the
published Manager before the stable pointer moves. These checks validate planning
and launcher metadata; fixture tests cover installation and Prism ZIP import.


In the desktop Install new wizard, select an existing parent folder, such as your
Prism Launcher `instances` folder. Manager creates `TerraFirmaGreg-NsTut` inside
it, or adds a numeric suffix if that name is already taken. The review screen
shows the exact child destination before downloads begin. Other folders and files
in the selected parent are preserved. The CLI `install --root` option continues
to specify the exact new or empty destination rather than a parent folder.

## Jenkins CI verification

CI validates the Node 22 frontend, Rust tests and Clippy, promoted TFG
install/update smoke tests, and unsigned Linux and Windows Tauri installers.
Linux AppImage/DEB and Windows NSIS/MSI packages must be bound to one exact
source commit. Protected WiX ICE and read-only installer consumers verify the
Windows package; no release signing key or publishing permission is needed.
CI results must be traced to the original source SHA and authoritative Jenkins
commit-status issuer rather than any release-publishing workflow.

A signed owner-PR Jenkins canary also verifies the protected Windows MSI ICE
broker against the exact GitHub merge tree; GitHub Actions are not run.


