# Packs a Windows release build into a .zip, the download for Windows.
# Run it in PowerShell on Windows, after building:
#
#     cargo build --release --locked --target x86_64-pc-windows-msvc
#     scripts\make_zip.ps1 -Target x86_64-pc-windows-msvc
#
# (or aarch64-pc-windows-msvc, for PCs with ARM chips). The .zip is made in
# the build folder, as Sturdy-plus-<version>-windows-x64.zip or
# ...-windows-arm64.zip. ("+" is spelled out because GitHub renames downloads
# with unusual characters in their names.) Inside is a "Sturdy+" folder with
# the program, named Sturdy+.exe, and the fonts' licences.
#
# The GitHub Action in .github/workflows/release.yml runs this for both
# chips and publishes the .zip files.

param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc")]
    [string]$Target
)

# Stop at the first command that fails, instead of carrying on.
$ErrorActionPreference = "Stop"

# Run from the project folder, wherever this script was started from.
Set-Location (Join-Path $PSScriptRoot "..")

# Where cargo put the build: CARGO_TARGET_DIR if it is set, else "target".
$Build = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PWD "target" }
$Exe = Join-Path $Build "$Target\release\sturdy-plus.exe"
if (-not (Test-Path -LiteralPath $Exe)) {
    Write-Error "There's no $Exe yet. Build it first (see the top of this script)."
}

# The version the program was built with, read back from inside it (build.rs
# puts it there), so the .zip's name always matches the program it holds.
$Version = (Get-Item -LiteralPath $Exe).VersionInfo.ProductVersion
if (-not $Version) {
    Write-Error "$Exe has no version inside it. Was it built with build.rs?"
}
$Chip = if ($Target -like "aarch64-*") { "arm64" } else { "x64" }
$Zip = Join-Path $Build "Sturdy-plus-$Version-windows-$Chip.zip"

# What goes in, and the name each file has inside the zip. Everything is in
# a "Sturdy+" folder, so unzipping gives one tidy folder. The fonts
# themselves are inside the program, but their licence (the SIL Open Font
# License) asks for a copy of it to go along with them.
$Files = [ordered]@{ "Sturdy+/Sturdy+.exe" = $Exe }
foreach ($Licence in Get-ChildItem -LiteralPath "assets\fonts" -Filter "*-OFL.txt") {
    $Files["Sturdy+/Font licences/$($Licence.Name)"] = $Licence.FullName
}

# Each file is added by name with .NET's own zip writer, rather than with
# Compress-Archive or by zipping a folder: in Windows PowerShell those write
# "\" between folder names, which unzip tools on other systems misread.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
if (Test-Path -LiteralPath $Zip) { Remove-Item -LiteralPath $Zip }
$Archive = [System.IO.Compression.ZipFile]::Open($Zip, "Create")
try {
    foreach ($Name in $Files.Keys) {
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $Archive, $Files[$Name], $Name, "Optimal") | Out-Null
    }
} finally {
    # Writes the zip's table of contents. Without it the file is unreadable.
    $Archive.Dispose()
}
Write-Output "Saved $Zip"
