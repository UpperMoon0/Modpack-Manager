# Verify a download

Find the version in the [updater feed](https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json) and open the matching tag in [GitHub Releases](https://github.com/UpperMoon0/Modpack-Manager/releases). Download the installer and its checksum list from that same release.

## Windows

In PowerShell, replace the placeholder with your downloaded file name. For an MSI, use the MSI file name instead.

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\<installer>.exe'
Get-Content -LiteralPath '.\SHA256SUMS-windows.txt'
```

Compare the hash with the entry for that exact file. A matching checksum helps detect damage or a mix-up between releases. Stop if it differs.

## Linux

Download `SHA256SUMS-linux.txt` to the same directory as the AppImage or DEB. From that directory, run the following command.

```sh
sha256sum --check --ignore-missing SHA256SUMS-linux.txt
```

Confirm that the installer you selected is listed as `OK`. The server CLI has its own checksum file beside its archive.

## How application updates are signed

The Tauri updater verifies the downloaded artifact against the public key embedded in [the desktop configuration](src-tauri/tauri.conf.json). If an old client cannot authenticate the current feed, follow the [manual upgrade guide](docs/UPGRADING.md). Never disable signature verification to install an update.

Windows Authenticode identifies the publisher to Windows and is independent of Tauri update verification. A Windows installer may lack an Authenticode signature even when its updater artifact is signed. Installer validation with WiX ICE checks the MSI database and does not establish publisher identity.

## Release requirements

The protected publisher verifies the source and packages, signs the updater artifacts and checks the published assets before activating the feed. A missing updater key or invalid signature blocks publication. Keep signing credentials on the protected publisher and out of source, ordinary build workers and logs.

When Windows Authenticode is enabled, use a trusted code-signing certificate with a private key, timestamp the signature and verify both the EXE and MSI before publishing. The updater signature remains mandatory.
