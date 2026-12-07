<#
.SYNOPSIS
Boots Armbian's Linux on the Orange Pi Zero 2W over FEL, with no SD card
image: a Linux reference on the board in about two minutes.

.DESCRIPTION
Builds, into artifacts/fel-linux (gitignored):

1. BL31 from TF-A, and U-Boot proper with a boot command that starts the
   kernel from memory, both in Zomp's public build image
   ghcr.io/zompinc/uboot-arm64-toolchain, with Podman (or Docker with
   -Engine docker). Built once; -Rebuild builds them again.
1. The kernel, device tree and an initramfs from the Armbian image, with
   ramroot (https://github.com/zompinc/ramroot), installed by
   `cargo install --git https://github.com/zompinc/ramroot`.

Then sunxi-run loads U-Boot's SPL (artifacts/sunxi-spl.bin, from
scripts/build-spl.ps1), U-Boot, the device tree, the kernel and the
initramfs into DRAM over FEL, and starts BL31. Linux is up when the console
shows "RAMROOT ready"; a root shell runs on the serial console (115200).
The UWE5622 drivers are loaded; for Bluetooth, run
`rfkill unblock all; hciattach_opi -s 1500000 /dev/ttyBT0 sprd`.
`echo b > /proc/sysrq-trigger` resets the board back into FEL.

FEL writes about 320 KB/s, so the load takes about 100 s.

TF-A, U-Boot and Armbian's kernel and userland are tools this repo runs,
never part of what it ships, so everything built stays in artifacts.

.PARAMETER Image
The Armbian image (.img.xz or .img) for the Zero 2W. Defaults to the only
Armbian_*Orangepizero2w*.img.xz in artifacts.

.PARAMETER Port
The console's serial port; sunxi-run's default otherwise.

.PARAMETER NoBoot
Builds the files without loading them.

.PARAMETER Rebuild
Builds BL31 and U-Boot again.

.PARAMETER Engine
The container command: podman (default) or docker.

.EXAMPLE
pwsh -File scripts/fel-linux.ps1 -Port COM10
#>
param(
  [string] $Image,
  [string] $Port,
  [switch] $NoBoot,
  [switch] $Rebuild,
  [string] $Engine = 'podman'
)

$ErrorActionPreference = 'Stop'

$TfaTag = 'lts-v2.14.11'
$TfaRepo = 'https://github.com/ARM-software/arm-trusted-firmware.git'
$UbootTag = 'v2026.10'
$UbootRepo = 'https://source.denx.de/u-boot/u-boot.git'
$BuildImage = 'ghcr.io/zompinc/uboot-arm64-toolchain:latest'

# Where sunxi-run's --data puts each file: a 32-bit length at the address,
# the file from 4 bytes on. U-Boot's boot command below reads the files from
# there, and the initramfs's length from its length word.
$UbootAt = 0x49fffffc    # U-Boot at 0x4a000000, where BL31 enters it
$DtbAt = 0x4f9ffffc      # device tree at 0x4fa00000
$KernelAt = 0x43fffffc   # Image.gz at 0x44000000, unzipped to 0x40200000
$InitrdAt = 0x4ffffffc   # initramfs at 0x50000000
$BootCommand = 'setenv bootargs console=ttyS0,115200 rdinit=/init loglevel=7; ' +
  'setexpr.l isz *0x4ffffffc; unzip 0x44000000 0x40200000; ' +
  'booti 0x40200000 0x50000000:${isz} 0x4fa00000'

$root = Split-Path -Parent $PSScriptRoot
$artifacts = Join-Path $root 'artifacts'
$out = Join-Path $artifacts 'fel-linux'
New-Item -ItemType Directory -Force $out | Out-Null

function Invoke-Build([string] $Name, [string] $Script, [string[]] $Files) {
  $container = "fel-linux-$Name-$PID"
  & $Engine run --pull newer --name $container $BuildImage bash -c ($Script -replace "`r", '')
  $status = $LASTEXITCODE
  try {
    if ($status -ne 0) { throw "The $Name build failed (exit $status)." }
    foreach ($f in $Files) {
      & $Engine cp "${container}:/out/$f" (Join-Path $out $f)
      if ($LASTEXITCODE -ne 0) { throw "Copying $f out of the $Name build failed." }
    }
  }
  finally {
    & $Engine rm -f $container | Out-Null
  }
}

$bl31 = Join-Path $out 'bl31.elf'
if ($Rebuild -or -not (Test-Path $bl31)) {
  Invoke-Build 'tfa' @"
set -eu
git -c advice.detachedHead=false clone -q --depth 1 --branch $TfaTag $TfaRepo /tfa
cd /tfa
make -s -j`$(nproc) CROSS_COMPILE=aarch64-linux-gnu- PLAT=sun50i_h616 DEBUG=0 bl31
mkdir -p /out
cp build/sun50i_h616/release/bl31/bl31.elf /out/
"@ @('bl31.elf')
}

$uboot = Join-Path $out 'u-boot.bin'
if ($Rebuild -or -not (Test-Path $uboot)) {
  Invoke-Build 'u-boot' @"
set -eu
git -c advice.detachedHead=false clone -q --depth 1 --branch $UbootTag $UbootRepo /u-boot
cd /u-boot
make -s orangepi_zero2w_defconfig
cat >> .config <<'CFG'
CONFIG_BOOTDELAY=0
CONFIG_USE_BOOTCOMMAND=y
CONFIG_BOOTCOMMAND="$BootCommand"
CONFIG_ENV_IS_NOWHERE=y
# CONFIG_ENV_IS_IN_FAT is not set
# CONFIG_ENV_IS_IN_EXT4 is not set
# CONFIG_ENV_IS_IN_MMC is not set
# CONFIG_ENV_IS_IN_SPI_FLASH is not set
CONFIG_CMD_SETEXPR=y
CONFIG_CMD_UNZIP=y
CFG
make -s olddefconfig
make -s -j`$(nproc) CROSS_COMPILE=aarch64-linux-gnu- BL31=/dev/null SCP=/dev/null u-boot.bin
mkdir -p /out
cp u-boot.bin /out/
"@ @('u-boot.bin')
}

if (-not $Image) {
  $found = @(Get-ChildItem $artifacts -Filter 'Armbian_*Orangepizero2w*.img.xz')
  if ($found.Count -ne 1) {
    throw "Expected one Armbian_*Orangepizero2w*.img.xz in artifacts, found $($found.Count); pass -Image."
  }
  $Image = $found[0].FullName
}
if (-not (Get-Command ramroot -ErrorAction SilentlyContinue)) {
  throw 'ramroot is not installed: cargo install --git https://github.com/zompinc/ramroot'
}
ramroot build --board orangepi-zero2w $Image $out
if ($LASTEXITCODE -ne 0) { throw 'ramroot failed.' }

if ($NoBoot) { return }

if (-not $env:SUNXI_SPL) { $env:SUNXI_SPL = Join-Path $artifacts 'sunxi-spl.bin' }
if (-not (Test-Path $env:SUNXI_SPL)) {
  throw "No SPL at $env:SUNXI_SPL: run scripts/build-spl.ps1 first."
}
$runArgs = @(
  $bl31,
  '--data', ('{0:x}={1}' -f $UbootAt, $uboot),
  '--data', ('{0:x}={1}' -f $DtbAt, (Join-Path $out 'board.dtb')),
  '--data', ('{0:x}={1}' -f $KernelAt, (Join-Path $out 'Image.gz')),
  '--data', ('{0:x}={1}' -f $InitrdAt, (Join-Path $out 'initramfs.cpio.gz')),
  '--until', 'RAMROOT ready|Kernel panic', '--timeout', '400'
)
if ($Port) { $runArgs += @('--port', $Port) }
sunxi-run @runArgs
if ($LASTEXITCODE -ne 0) { throw "sunxi-run failed (exit $LASTEXITCODE)." }
Write-Host 'Linux is up: its shell is on the serial console.'
