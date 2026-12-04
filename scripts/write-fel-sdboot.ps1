<#
.SYNOPSIS
Makes an SD card that boots the Orange Pi Zero 2W straight into FEL.

.DESCRIPTION
Writes sunxi-tools' fel-sdboot.sunxi (8 KiB) at byte offset 8 KiB of the
card, where the H616 boot ROM looks for a boot program. That program jumps
into the boot ROM's FEL mode, so sunxi-run can load programs over USB.
Partitions on the card are untouched, as long as the first one starts at
16 KiB or later (cards from the factory start theirs at 4 MiB).

The disk must be a USB SD/MMC reader: the script refuses anything else, and
GPT disks, whose partition table sits where the boot program goes. Raw disk
writes need an elevated PowerShell (on Windows 11, `sudo pwsh`).

.PARAMETER DiskNumber
The card's disk number, as Get-Disk shows it.

.EXAMPLE
sudo pwsh -File scripts/write-fel-sdboot.ps1 -DiskNumber 2
#>
param(
  [Parameter(Mandatory)]
  [int] $DiskNumber
)

$ErrorActionPreference = 'Stop'

# sunxi-tools at a known commit, and the file's hash there.
$Commit = '0237931bb3d66de17c441a3c94d0e4b39e1308d1'
$Sha256 = '2ccec08a026840571f3804671ba72afae840db27112a43f2b1f122075bc808bc'
$Url = "https://raw.githubusercontent.com/linux-sunxi/sunxi-tools/$Commit/bin/fel-sdboot.sunxi"
$Offset = 8 * 1024

$disk = Get-Disk -Number $DiskNumber
if ($disk.BusType -ne 'USB' -or $disk.FriendlyName -notmatch 'SD/MMC') {
  throw "Disk $DiskNumber is '$($disk.FriendlyName)' on $($disk.BusType), not a USB SD/MMC reader."
}
if ($disk.Size -eq 0) {
  throw "Disk $DiskNumber has no card in it."
}
if ($disk.PartitionStyle -eq 'GPT') {
  throw "Disk $DiskNumber is GPT; its partition table would be overwritten. Use an MBR card."
}
$first = Get-Partition -DiskNumber $DiskNumber -ErrorAction SilentlyContinue |
  Sort-Object Offset | Select-Object -First 1
if ($first -and $first.Offset -lt 2 * $Offset) {
  throw "The first partition starts at $($first.Offset) bytes, inside the boot program's place."
}

$root = Split-Path -Parent $PSScriptRoot
$artifacts = Join-Path $root 'artifacts'
New-Item -ItemType Directory -Force $artifacts | Out-Null
$file = Join-Path $artifacts 'fel-sdboot.sunxi'
Invoke-WebRequest -Uri $Url -OutFile $file
$actual = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLowerInvariant()
if ($actual -ne $Sha256) {
  throw "fel-sdboot.sunxi has SHA-256 $actual, expected $Sha256."
}
$bytes = [IO.File]::ReadAllBytes($file)

$sizeGb = [math]::Round($disk.Size / 1GB, 1)
Write-Host "Writing $($bytes.Length) bytes at offset $Offset of disk $DiskNumber ($($disk.FriendlyName), $sizeGb GB)"
$stream = [IO.FileStream]::new("\\.\PhysicalDrive$DiskNumber", 'Open', 'ReadWrite')
try {
  $stream.Seek($Offset, 'Begin') | Out-Null
  $stream.Write($bytes, 0, $bytes.Length)
  $stream.Flush()

  # Read it back.
  $check = [byte[]]::new($bytes.Length)
  $stream.Seek($Offset, 'Begin') | Out-Null
  $read = 0
  while ($read -lt $check.Length) {
    $n = $stream.Read($check, $read, $check.Length - $read)
    if ($n -eq 0) { break }
    $read += $n
  }
  if ([Convert]::ToBase64String($check) -ne [Convert]::ToBase64String($bytes)) {
    throw 'The boot program read back from the card differs from what was written.'
  }
}
finally {
  $stream.Dispose()
}
Write-Host 'Done: the card boots the board into FEL.'
