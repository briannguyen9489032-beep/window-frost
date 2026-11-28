[CmdletBinding()]
param(
    [switch]$SkipReleaseTests
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

try {
    function Invoke-NativeChecked {
        param(
            [string]$Label,
            [scriptblock]$Command
        )
        Write-Host "==> $Label"
        $prevPref = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            & $Command
        }
        finally {
            $ErrorActionPreference = $prevPref
        }
        if ($LASTEXITCODE -ne 0) {
            throw "$Label failed with exit code $LASTEXITCODE"
        }
    }

    function Invoke-PackageTests {
        param(
            [string]$ProfileName,
            [string[]]$ExtraArgs
        )
        $packages = @('wf-core', 'wf-sim', 'wf-render', 'wf-win32', 'wf-app')
        $totalPassed = 0

        foreach ($pkg in $packages) {
            Write-Host "==> cargo test ($ProfileName) -p $pkg"
            $prevPref = $ErrorActionPreference
            $ErrorActionPreference = 'Continue'
            try {
                $output = & cargo test -p $pkg --locked @ExtraArgs 2>&1
            }
            finally {
                $ErrorActionPreference = $prevPref
            }

            foreach ($line in $output) {
                Write-Host $line
            }
            if ($LASTEXITCODE -ne 0) {
                throw "cargo test ($ProfileName) -p $pkg failed with exit code $LASTEXITCODE"
            }

            $pkgPassed = 0
            $pkgFailed = 0
            foreach ($line in $output) {
                $text = [string]$line
                if ($text -match 'test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed;') {
                    $pkgPassed += [int]$Matches[1]
                    $pkgFailed += [int]$Matches[2]
                }
            }
            if ($pkgFailed -gt 0) {
                throw "Package $pkg ($ProfileName) reported $pkgFailed failed tests"
            }
            if ($pkgPassed -le 0) {
                throw "Zero-test guardrail triggered: $pkg ($ProfileName) ran 0 tests"
            }
            $totalPassed += $pkgPassed
        }

        Write-Host "==> $ProfileName test total: $totalPassed passed across $($packages.Count) crates"
    }

    Invoke-NativeChecked 'cargo fmt --all --check' { cargo fmt --all --check }
    Invoke-NativeChecked 'cargo clippy --workspace --all-targets -- -D warnings' {
        cargo clippy --workspace --all-targets -- -D warnings
    }

    Invoke-PackageTests 'debug' @()
    if (-not $SkipReleaseTests) {
        Invoke-PackageTests 'release' @('--release')
    }

    Invoke-NativeChecked 'cargo build --release --target x86_64-pc-windows-msvc --locked' {
        cargo build --release --target x86_64-pc-windows-msvc --locked
    }

    $exePath = Join-Path $repoRoot 'target\x86_64-pc-windows-msvc\release\window-frost.exe'
    if (-not (Test-Path $exePath)) {
        throw "Release executable missing at $exePath"
    }

    $bytes = [System.IO.File]::ReadAllBytes($exePath)
    $peOffset = [System.BitConverter]::ToInt32($bytes, 0x3C)
    if ([System.Text.Encoding]::ASCII.GetString($bytes, $peOffset, 4) -ne "PE`0`0") {
        throw "Invalid PE header signature in $exePath"
    }

    $coffOffset = $peOffset + 4
    $numSections = [System.BitConverter]::ToUInt16($bytes, $coffOffset + 2)
    $optSize = [System.BitConverter]::ToUInt16($bytes, $coffOffset + 16)
    $optOffset = $coffOffset + 20
    $magic = [System.BitConverter]::ToUInt16($bytes, $optOffset)
    if ($magic -ne 0x20B) {
        throw "Expected PE32+ (0x20B) binary, found 0x$($magic.ToString('X'))"
    }

    $subsystem = [System.BitConverter]::ToUInt16($bytes, $optOffset + 68)
    if ($subsystem -ne 2) {
        throw "Expected IMAGE_SUBSYSTEM_WINDOWS_GUI (2), found subsystem $subsystem"
    }

    $importRva = [System.BitConverter]::ToUInt32($bytes, $optOffset + 112 + 8)
    $sectionOffset = $optOffset + $optSize
    $sections = @()
    for ($i = 0; $i -lt $numSections; $i++) {
        $s = $sectionOffset + ($i * 40)
        $vSize = [System.BitConverter]::ToUInt32($bytes, $s + 8)
        $va = [System.BitConverter]::ToUInt32($bytes, $s + 12)
        $rSize = [System.BitConverter]::ToUInt32($bytes, $s + 16)
        $rOff = [System.BitConverter]::ToUInt32($bytes, $s + 20)
        $span = [Math]::Max($vSize, $rSize)
        $sections += [PSCustomObject]@{ VA = $va; Span = $span; RawOffset = $rOff }
    }

    function Convert-RvaToOffset([uint32]$rva) {
        foreach ($sec in $sections) {
            if ($rva -ge $sec.VA -and $rva -lt ($sec.VA + $sec.Span)) {
                return [int]($sec.RawOffset + ($rva - $sec.VA))
            }
        }
        return -1
    }

    $dlls = @()
    if ($importRva -ne 0) {
        $off = Convert-RvaToOffset $importRva
        while ($off -ge 0) {
            $nameRva = [System.BitConverter]::ToUInt32($bytes, $off + 12)
            if ($nameRva -eq 0) { break }
            $nameOff = Convert-RvaToOffset $nameRva
            if ($nameOff -lt 0) { break }
            $end = $nameOff
            while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) { $end++ }
            $dllName = [System.Text.Encoding]::ASCII.GetString($bytes, $nameOff, $end - $nameOff)
            $dlls += $dllName
            if ($dllName -match '^(?i)(vcruntime|msvcp|msvcr|ucrtbase|api-ms-win-crt)') {
                throw "Dynamic CRT dependency forbidden for portable binary: $dllName"
            }
            $off += 20
        }
    }

    $sha256 = (Get-FileHash -Path $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host "==> Provenance summary:"
    Write-Host "    Artifact:  $exePath"
    Write-Host "    Size:      $($bytes.Length) bytes"
    Write-Host "    Subsystem: $subsystem (IMAGE_SUBSYSTEM_WINDOWS_GUI)"
    Write-Host "    SHA-256:   $sha256"
    Write-Host "    DLLs:      $($dlls -join ', ')"
}
finally {
    Pop-Location
}
