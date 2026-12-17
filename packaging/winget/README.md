# winget manifests

glide's package for the Windows Package Manager, `haripopuri22.Glide`. The
files under `manifests/` mirror their path in
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs); a pull
request there publishes them.

How it installs: the release zip as a **portable** package. winget unpacks the
whole zip (glide, glide's tray and the bundled brain) into its own packages
folder and, because `ArchiveBinariesDependOnPath` is set, puts that folder on
`PATH` instead of linking the programs elsewhere: glide finds its brain next
to its own program. A portable package adds no Start menu entry; start glide
with `glide-tray`.

For a new release:

1. Copy the last version's folder to the new version number.
2. In all three files, change `PackageVersion`; in the installer file, change
   the URL's tag, `InstallerSha256` (the release's `SHA256SUMS`, upper case)
   and `ReleaseDate`; in the locale file, `ReleaseNotesUrl`.
3. Check: `winget validate --manifest packaging\winget\manifests\h\haripopuri22\Glide\<version>`.
4. Open a pull request to microsoft/winget-pkgs with the new folder.
