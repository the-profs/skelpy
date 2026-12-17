# Installs the skelpy command for Windows from a release of github.com/the-profs/skelpy, checked against the sums the
# release publishes, and puts its folder on the user's PATH:
#
#   irm https://raw.githubusercontent.com/the-profs/skelpy/main/install.ps1 | iex
#
# SKELPY_VERSION names a release, 0.6.0, rather than the latest; SKELPY_INSTALL the folder the command goes into,
# rather than %LOCALAPPDATA%\Programs\skelpy.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'https://github.com/the-profs/skelpy/releases'
$name = 'skelpy-windows-x64.exe'
if ($env:SKELPY_VERSION) { $base = "$repo/download/v$($env:SKELPY_VERSION.TrimStart('v'))" } else { $base = "$repo/latest/download" }
if ($env:SKELPY_INSTALL) { $into = $env:SKELPY_INSTALL } else { $into = Join-Path $env:LOCALAPPDATA 'Programs\skelpy' }

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("skelpy-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
try {
  Write-Host "skelpy: downloading $name from $base"
  Invoke-WebRequest -Uri "$base/$name" -OutFile (Join-Path $work $name) -UseBasicParsing
  Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile (Join-Path $work 'SHA256SUMS') -UseBasicParsing

  # The command is the one the release built, or nothing is installed.
  $line = Get-Content (Join-Path $work 'SHA256SUMS') | Where-Object { ($_ -split '\s+')[1] -eq $name } | Select-Object -First 1
  if (-not $line) { throw "the release lists no sum for $name" }
  $expected = ($line -split '\s+')[0].ToLowerInvariant()
  $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $work $name)).Hash.ToLowerInvariant()
  if ($actual -ne $expected) { throw "$name is not the file the release built: its sum is $actual, and the release says $expected" }

  New-Item -ItemType Directory -Force -Path $into | Out-Null
  $command = Join-Path $into 'skelpy.exe'
  Move-Item -Force (Join-Path $work $name) $command
  Write-Host "skelpy: $(& $command --version) is in $into"

  # The folder on the user's PATH, for the shells opened from now on.
  $path = [Environment]::GetEnvironmentVariable('Path', 'User')
  if (-not (($path -split ';') -contains $into)) {
    [Environment]::SetEnvironmentVariable('Path', ($(if ($path) { "$path;$into" } else { $into })), 'User')
    Write-Host "skelpy: $into is on your PATH in the shells you open from now on"
  }
} finally {
  Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
