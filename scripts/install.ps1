# One-line Windows installer for Elucid:
#   irm https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.ps1 | iex
$ErrorActionPreference = "Stop"

$Repo = if ($env:ELUCID_REPO) { $env:ELUCID_REPO } else { "tttsff/elucid" }
$Version = $env:ELUCID_VERSION

$ApiUrl = if ($Version) {
  "https://api.github.com/repos/$Repo/releases/tags/$Version"
} else {
  "https://api.github.com/repos/$Repo/releases/latest"
}

Write-Host "Fetching Elucid release info from $Repo..."
$Release = Invoke-RestMethod -Uri $ApiUrl -Headers @{ "User-Agent" = "elucid-installer" }
$Tag = $Release.tag_name

$Asset = $Release.assets | Where-Object { $_.name -like "*-setup.exe" } | Select-Object -First 1
if (-not $Asset) {
  $Asset = $Release.assets | Where-Object { $_.name -like "*.msi" } | Select-Object -First 1
}
if (-not $Asset) {
  throw "No Windows installer (.exe or .msi) found in release $Tag."
}

$SumsAsset = $Release.assets | Where-Object { $_.name -eq "SHA256SUMS" } | Select-Object -First 1
$TmpDir = Join-Path $env:TEMP "elucid-install-$PID"
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
  $InstallerPath = Join-Path $TmpDir $Asset.name
  Write-Host "Downloading $($Asset.name) ($Tag)..."
  Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $InstallerPath -UseBasicParsing

  if ($SumsAsset) {
    $SumsPath = Join-Path $TmpDir "SHA256SUMS"
    Invoke-WebRequest -Uri $SumsAsset.browser_download_url -OutFile $SumsPath -UseBasicParsing
    $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match ([regex]::Escape($Asset.name) + "$") } | Select-Object -First 1
    if (-not $ExpectedLine) {
      throw "Could not find $($Asset.name) in SHA256SUMS."
    }
    $Expected = ($ExpectedLine -split "\s+")[0].ToLowerInvariant()
    $Actual = (Get-FileHash -Path $InstallerPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
      throw "SHA-256 mismatch for $($Asset.name)! Expected $Expected, got $Actual."
    }
    Write-Host "Verified SHA-256 checksum."
  }

  Write-Host "Launching $($Asset.name)..."
  Start-Process -FilePath $InstallerPath -Wait
  Write-Host "Elucid $Tag installed!"
} finally {
  Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $TmpDir
}
