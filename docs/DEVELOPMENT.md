# Server and contributor guide

## Headless installation

Download the Linux server CLI from the [current release](../README.md#install-manager) and verify its checksum. To prepare a **client** instance, pass an exact new or empty destination.

```sh
modpackctl install --tfg --root /path/to/new-instance --dry-run --json
modpackctl install --tfg --root /path/to/new-instance --json
```

## Patch a TFG server

Stop the server and back up its files. Preview the plan and inspect changes to authentication, networking, managed mods and configuration before applying it. A pack can change `online-mode`. Check the resulting server properties before reopening access.

```sh
modpackctl plan --tfg --target server --root /srv/tfg
modpackctl apply --tfg --target server --root /srv/tfg
```

The [server wrapper](../scripts/patch-server.sh) previews the live changes before applying. Use `DRY_RUN=1 ./scripts/patch-server.sh /srv/tfg` for a preview only. Use `PATCH_CHANNEL` or `PATCH_MANIFEST` for a custom patch set.

## Source layout

| Path | Responsibility |
| --- | --- |
| [src](../src) | React and TypeScript library, game setup, activity and app updates |
| [src-tauri](../src-tauri) | Desktop commands, game detection, launch and updater integration |
| [patch-core](../crates/patch-core/src) | Game-specific release checks, patch engine, backups and rollback |
| [modpackctl](../crates/modpackctl) | Headless client and server commands |
| [examples](../examples) | Sample patch channels and manifests |
| [scripts](../scripts) | Release checks and server tooling |

The patch engine checks artifact hashes and destination paths, locks each installation during writes, backs up changed files and attempts rollback on failure. Client and server patch states are separate. See the [operation schema](../crates/patch-core/src/schema.rs) for the supported operations and [TFG compatibility](TFG_COMPATIBILITY.md) for pack-specific checks.

## Build and test

Run the frontend checks from the repository root.

    npm install
    npm test
    npm run test:release
    npm run build

Test the Rust engine and CLI.

    cargo test -p patch-core -p modpackctl
    cargo clippy -p patch-core -p modpackctl --all-targets -- -D warnings

Build the Windows app with the MSVC C++ workload and Windows SDK installed.

    npm run tauri build -- --debug

Build the Linux app on Debian 13 or equivalent with Rust and Node.js installed.

    sudo apt-get update
    sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
      libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf
    npm run tauri:linux -- --debug

Configured builds receive `MODPACK_MANAGER_STARDEW_BROKER` at compile time. Keep its value out of the repository. The service issues short-lived download tickets. Players do not need GitHub or vault credentials.

## Release verification

Jenkins validates the frontend, Rust tests, Clippy, TFG promotion checks and desktop packages. Verify the Jenkins result against the reviewed source tree. Windows MSI packages require protected ICE validation. Release publication also requires signed updater artifacts and a matching public feed. See [signing and verification](../CODE_SIGNING.md).

Keep installation and troubleshooting guides focused on the current app. Put release-specific changes in the changelog or GitHub release notes. Link to the live feed for the current version.

### Stardew pack catalogs

Manager accepts the original ordered catalog and extensible catalogs with
`schemaVersion` 2. Keep SMAPI first. Other components can appear in any order.
For a new bundled mod declare `id`, `version`, `folder`, `name` and `source` set to
`local`. Include its files under `Mods/<folder>/` in the broker archive and its
checksum index. The ID and version must match the manifest. Use a unique folder
and display name. The loader and Simple Logistics retain their dedicated source
checks. Schemas 1 and 2 remain install-only. Schema 3 requires a cumulative `managedHistory` list. A record contains
`id`, `version` and `treeSha256`. Hash sorted UTF-8 paths relative to the mod
root (forward slashes), each followed by one NUL and the file's lowercase
SHA-256 hex. Exclude only root config.json (ASCII case insensitive). Keep old
records when updating the pack so skipped releases work without a local receipt.
Active IDs take precedence. An omitted ID is retired only if present in history;
no remote filesystem paths are accepted. The local review fingerprint includes
settings and the actual folder. Disabled copies are not managed.
