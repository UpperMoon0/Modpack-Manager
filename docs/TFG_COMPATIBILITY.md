# TerraFirmaGreg compatibility and repair

Manager reads the [TFG fork](https://github.com/UpperMoon0/TFG-Modern-Fork) stable pointer, verifies the matching immutable release metadata and uses its generated manifest. The desktop installer, updater and server CLI use this same release source.

## Choose the right folder

For a fresh desktop install, choose an existing parent directory. Manager previews a unique child folder and stages downloads, unpacked files and the Prism import ZIP beside it. Allow space for all three. The CLI takes the exact new or empty destination instead.

For an existing pack, select the instance’s game folder. Check that it contains the expected pack files. A Prism export ZIP or the parent of all your instances is unsuitable. After importing a ZIP, link the folder created by Prism. **Activity** retains the import location if you installed in the background.

## Update an existing base

Close the game and back up the entire instance, including worlds. Manager checks the installed base, downloads verified replacements and applies the managed changes. It preserves custom files and carries supported configuration changes into updated defaults. Read the plan for managed replacements and obsolete files before confirming.

A completed base marker and matching Manager state allow repair of a missing or changed core file. If a migration was interrupted, run the update check again. Keep the marker, Manager state and backups intact. If the source base cannot be verified, create a fresh instance in a separate folder and keep the old instance until you have verified your worlds.

## Compatibility checks for maintainers

The promoted release supplies the base marker and Pakku launcher metadata. New bases using the supported Minecraft and Forge runtime can ship through the fork without maintaining a list of base versions in the app. A runtime change requires compatibility review. Inconsistent markers, incomplete migrations and unsupported runtime combinations block installation.

Manager CI runs [the promotion check](../scripts/check-tfg-promotion.sh) against the promoted release. The check covers client and server plans and the installation dry run. Fixture tests cover archive generation and Prism import. Check the published Manager against a candidate base before moving the stable pointer.
