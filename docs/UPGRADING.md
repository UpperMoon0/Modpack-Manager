# Update Modpack Manager

Updating Manager changes the desktop app. Use **My packs** to update game files separately.

## In-app updates

Manager checks on startup and every six hours. On Windows and Linux AppImage installations, open **Settings → Check for app updates** to check immediately. Finish any active operations, close the game, then choose **Update app and restart** when offered. Keep the AppImage in a writable directory. For Debian package installations, install the latest DEB manually.

## Manual upgrade and signing-key migration

Older installations can use a different signing key and feed. If the app reports it is current but the [current updater feed](https://raw.githubusercontent.com/UpperMoon0/Modpack-Manager/refs/heads/main/updater-v2/latest.json) lists a newer release, upgrade manually.

1. Back up your pack folders, worlds, saves and Manager preferences. Keep your existing installation and application data.
2. Find the matching tag on [GitHub Releases](https://github.com/UpperMoon0/Modpack-Manager/releases). Check the tag against the feed even if GitHub highlights a different release as **Latest**.
3. Download the same installer type you used previously. [Verify its checksum](../CODE_SIGNING.md) before opening it.
4. Close Manager and your games. Install over the existing application, or replace the AppImage in its current folder. Cancel any prompt to remove user data.
5. Reopen Manager. Confirm the version in **Settings**, check the paths in **My packs**, and check for app updates again.

If a signature or checksum fails, stop. Download a fresh copy from the matching official release. Keep your backups and report persistent failures with the platform, installer filename and error text.
