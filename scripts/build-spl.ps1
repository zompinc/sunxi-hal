<#
.SYNOPSIS
Builds mainline U-Boot's SPL for the Orange Pi Zero 2W, which sets up DRAM.

.DESCRIPTION
Builds spl/sunxi-spl.bin from U-Boot's orangepi_zero2w_defconfig in Zomp's
public U-Boot build image, ghcr.io/zompinc/uboot-arm64-toolchain (the aarch64
cross compiler and U-Boot's host build tools), with Podman, or Docker with
-Engine docker, and writes it to artifacts/sunxi-spl.bin. sunxi-run loads it
over FEL before a program that lives in DRAM, and `sunxi-run --image` puts it
at the start of an SPI flash image. U-Boot is GPL-2.0: the binary stays in
the gitignored artifacts folder and is never committed, and a flash image
that contains it carries U-Boot's license for that part.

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
$Image = 'ghcr.io/zompinc/uboot-arm64-toolchain:latest'
$Name = "sunxi-spl-build-$PID"

$build = @"
set -eu
git -c advice.detachedHead=false clone -q --depth 1 --branch $Tag $Repo /u-boot
cd /u-boot
make -s orangepi_zero2w_defconfig
# For booting from the SPI flash (sunxi_hal::flash_boot): load the program
# from 1 MiB, as a U-Boot legacy image. Over FEL neither matters.
./scripts/config --set-val SYS_SPI_U_BOOT_OFFS 0x100000 -e SPL_LEGACY_IMAGE_FORMAT
make -s olddefconfig
make -s -j`$(nproc) CROSS_COMPILE=aarch64-linux-gnu- spl/sunxi-spl.bin
mkdir -p /out
cp spl/sunxi-spl.bin /out/
git rev-parse HEAD > /out/u-boot-commit
"@ -replace "`r", ''

$root = Split-Path -Parent $PSScriptRoot
$artifacts = Join-Path $root 'artifacts'
New-Item -ItemType Directory -Force $artifacts | Out-Null

& $Engine run --pull newer --name $Name $Image bash -c $build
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
