# Download the pinned Tectonic release and install it as NoteDeck's sidecar:
#   src-tauri\binaries\notedeck-tectonic-<rust host triple>.exe
$ErrorActionPreference = "Stop"
$Version = "0.17.0"
Set-Location (Join-Path $PSScriptRoot "..")
$Triple = if ($args.Count -gt 0) { $args[0] } else { ((rustc -vV) | Select-String "^host: ").ToString().Substring(6).Trim() }

switch -Wildcard ($Triple) {
  "x86_64-pc-windows-*" { $Asset = "tectonic-$Version-x86_64-pc-windows-msvc.zip"; $Sha = "f61ce51f0b0ade1015b7de7ef368541c5424e9756ecbd0d7af97d6d48030845f" }
  default { throw "No pinned Tectonic build for $Triple" }
}

$Url = "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40$Version/$Asset"
$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("nd-tectonic-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
  Write-Host "Downloading $Asset"
  Invoke-WebRequest -Uri $Url -OutFile (Join-Path $Tmp $Asset) -UseBasicParsing
  $Actual = (Get-FileHash -Algorithm SHA256 (Join-Path $Tmp $Asset)).Hash.ToLower()
  if ($Actual -ne $Sha) { throw "Checksum mismatch for $Asset" }
  Expand-Archive -Path (Join-Path $Tmp $Asset) -DestinationPath $Tmp
  New-Item -ItemType Directory -Force -Path "src-tauri\binaries" | Out-Null
  $Out = "src-tauri\binaries\notedeck-tectonic-$Triple.exe"
  Copy-Item (Join-Path $Tmp "tectonic.exe") $Out -Force
  Write-Host "Installed $Out"
} finally {
  Remove-Item -Recurse -Force $Tmp
}
