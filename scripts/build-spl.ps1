<#
.SYNOPSIS
Builds mainline U-Boot's SPL for the Orange Pi Zero 2W, which sets up DRAM.

.DESCRIPTION
Builds spl/sunxi-spl.bin from U-Boot's orangepi_zero2w_defconfig in a Debian
container (Podman, or Docker with -Engine docker), and writes it to
artifacts/sunxi-spl.bin. sunxi-run loads it over FEL before a program that
lives in DRAM. U-Boot is GPL-2.0: it is a tool this repo runs, never part of
what it ships, so the binary stays in the gitignored artifacts folder.

.PARAMETER Engine
The container command: podman (default) or docker.

.EXAMPLE
pwsh -File scripts/build-spl.ps1
#>
param(
  [string] $Engine = 'podman'
)

$ErrorActionPreference = 'Stop'

$Tag = 'v2026.10'
$Repo = 'https://source.denx.de/u-boot/u-boot.git'
$Image = 'docker.io/library/debian:trixie'
$Name = "sunxi-spl-build-$PID"

$build = @"
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
  build-essential gcc-aarch64-linux-gnu bison flex bc git ca-certificates \
  python3 python3-dev python3-setuptools python3-pyelftools swig \
  libssl-dev libgnutls28-dev uuid-dev >/dev/null
git -c advice.detachedHead=false clone -q --depth 1 --branch $Tag $Repo /u-boot
cd /u-boot
make -s orangepi_zero2w_defconfig
make -s -j`$(nproc) CROSS_COMPILE=aarch64-linux-gnu- spl/sunxi-spl.bin
mkdir -p /out
cp spl/sunxi-spl.bin /out/
git rev-parse HEAD > /out/u-boot-commit
"@ -replace "`r", ''

$root = Split-Path -Parent $PSScriptRoot
$artifacts = Join-Path $root 'artifacts'
New-Item -ItemType Directory -Force $artifacts | Out-Null

& $Engine run --name $Name $Image bash -c $build
$status = $LASTEXITCODE
if ($status -ne 0) {
  & $Engine rm -f $Name | Out-Null
  throw "The SPL build failed (exit $status)."
}
try {
  & $Engine cp "${Name}:/out/sunxi-spl.bin" (Join-Path $artifacts 'sunxi-spl.bin')
  & $Engine cp "${Name}:/out/u-boot-commit" (Join-Path $artifacts 'sunxi-spl.u-boot-commit')
}
finally {
  & $Engine rm -f $Name | Out-Null
}
$size = (Get-Item (Join-Path $artifacts 'sunxi-spl.bin')).Length
Write-Host "Done: artifacts/sunxi-spl.bin ($size bytes, U-Boot $Tag)"
