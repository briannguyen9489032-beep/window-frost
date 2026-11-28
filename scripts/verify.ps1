[CmdletBinding()]
param(
    [switch]$SkipReleaseTests,
    [string]$CheckPePath = ''
)

$ErrorActionPreference = 'Stop'

function Test-PortablePe {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    if (-not (Test-Path -LiteralPath $Path)) {
        throw "Executable missing at $Path"
    }

    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Invalid DOS header signature in $Path"
    }

    $peOffset = [System.BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -lt 0 -or ($peOffset + 24) -gt $bytes.Length) {
        throw "Invalid PE header offset ($peOffset) in $Path"
    }
    if ([System.Text.Encoding]::ASCII.GetString($bytes, $peOffset, 4) -ne "PE`0`0") {
        throw "Invalid PE header signature in $Path"
    }

    $coffOffset = $peOffset + 4
    $numSections = [System.BitConverter]::ToUInt16($bytes, $coffOffset + 2)
    $optSize = [System.BitConverter]::ToUInt16($bytes, $coffOffset + 16)
    $optOffset = $coffOffset + 20
    if ($optSize -lt 112 -or ($optOffset + $optSize + ($numSections * 40)) -gt $bytes.Length) {
        throw "Truncated PE optional/section headers in $Path"
    }

    $magic = [System.BitConverter]::ToUInt16($bytes, $optOffset)
    if ($magic -ne 0x20B) {
        throw "Expected PE32+ (0x20B) binary, found 0x$($magic.ToString('X'))"
    }

    $imageBase = [System.BitConverter]::ToUInt64($bytes, $optOffset + 24)
    $subsystem = [System.BitConverter]::ToUInt16($bytes, $optOffset + 68)
    if ($subsystem -ne 2) {
        throw "Expected IMAGE_SUBSYSTEM_WINDOWS_GUI (2), found subsystem $subsystem"
    }

    $numDataDirs = [System.BitConverter]::ToUInt32($bytes, $optOffset + 108)
    $dataDirOffset = $optOffset + 112
    if (($dataDirOffset + ($numDataDirs * 8)) -gt ($optOffset + $optSize)) {
        throw "Truncated PE data directory table in $Path"
    }

    $sectionOffset = $optOffset + $optSize
    $sections = @()
    for ($i = 0; $i -lt $numSections; $i++) {
        $s = $sectionOffset + ($i * 40)
        $vSize = [System.BitConverter]::ToUInt32($bytes, $s + 8)
        $va = [System.BitConverter]::ToUInt32($bytes, $s + 12)
        $rSize = [System.BitConverter]::ToUInt32($bytes, $s + 16)
        $rOff = [System.BitConverter]::ToUInt32($bytes, $s + 20)
        $span = [Math]::Max($vSize, $rSize)
        $sections += [PSCustomObject]@{ VA = $va; Span = $span; RawOffset = $rOff; RawSize = $rSize }
    }

    function Convert-RvaToOffset([uint32]$rva) {
        foreach ($sec in $sections) {
            if ($rva -ge $sec.VA -and $rva -lt ($sec.VA + $sec.Span)) {
                $rel = $rva - $sec.VA
                if ($rel -ge $sec.RawSize) {
                    return -1
                }
                $fileOff = [int64]$sec.RawOffset + [int64]$rel
                if ($fileOff -lt 0 -or $fileOff -ge $bytes.Length) {
                    return -1
                }
                return [int]$fileOff
            }
        }
        return -1
    }

    function Read-AsciiZ([int]$offset) {
        if ($offset -lt 0 -or $offset -ge $bytes.Length) {
            throw "Invalid string offset ($offset) in $Path"
        }
        $end = $offset
        while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) {
            $end++
        }
        if ($end -ge $bytes.Length) {
            throw "Unterminated ASCII string at offset $offset in $Path"
        }
        return [System.Text.Encoding]::ASCII.GetString($bytes, $offset, $end - $offset)
    }

    function Assert-AllowedDll([string]$dllName, [string]$kind) {
        if ($dllName -match '^(?i)(vcruntime|msvcp|msvcr|ucrtbase|api-ms-win-crt)') {
            throw "Dynamic CRT dependency ($kind) forbidden for portable binary: $dllName"
        }
    }

    $stdDlls = @()
    if ($numDataDirs -gt 1) {
        $importRva = [System.BitConverter]::ToUInt32($bytes, $dataDirOffset + (1 * 8))
        if ($importRva -ne 0) {
            $off = Convert-RvaToOffset $importRva
            if ($off -lt 0 -or ($off + 20) -gt $bytes.Length) {
                throw "Invalid PE import directory RVA: 0x$($importRva.ToString('X'))"
            }
            while ($true) {
                if (($off + 20) -gt $bytes.Length) {
                    throw "Truncated PE import descriptor table at offset $off"
                }
                $origThunk = [System.BitConverter]::ToUInt32($bytes, $off + 0)
                $timeDate = [System.BitConverter]::ToUInt32($bytes, $off + 4)
                $fwdChain = [System.BitConverter]::ToUInt32($bytes, $off + 8)
                $nameRva = [System.BitConverter]::ToUInt32($bytes, $off + 12)
                $firstThunk = [System.BitConverter]::ToUInt32($bytes, $off + 16)
                if ($origThunk -eq 0 -and $timeDate -eq 0 -and $fwdChain -eq 0 -and $nameRva -eq 0 -and $firstThunk -eq 0) {
                    break
                }
                if ($nameRva -eq 0) {
                    break
                }
                $nameOff = Convert-RvaToOffset $nameRva
                if ($nameOff -lt 0) {
                    throw "Invalid PE import DLL name RVA: 0x$($nameRva.ToString('X'))"
                }
                $dllName = Read-AsciiZ $nameOff
                $stdDlls += $dllName
                Assert-AllowedDll $dllName 'standard import'
                $off += 20
            }
        }
    }

    $delayDlls = @()
    if ($numDataDirs -gt 13) {
        $delayRva = [System.BitConverter]::ToUInt32($bytes, $dataDirOffset + (13 * 8))
        if ($delayRva -ne 0) {
            $off = Convert-RvaToOffset $delayRva
            if ($off -lt 0 -or ($off + 32) -gt $bytes.Length) {
                throw "Invalid PE delay-import directory RVA: 0x$($delayRva.ToString('X'))"
            }
            while ($true) {
                if (($off + 32) -gt $bytes.Length) {
                    throw "Truncated PE delay-import descriptor table at offset $off"
                }
                $attrs = [System.BitConverter]::ToUInt32($bytes, $off + 0)
                $rawName = [System.BitConverter]::ToUInt32($bytes, $off + 4)
                $hmod = [System.BitConverter]::ToUInt32($bytes, $off + 8)
                $iat = [System.BitConverter]::ToUInt32($bytes, $off + 12)
                if ($attrs -eq 0 -and $rawName -eq 0 -and $hmod -eq 0 -and $iat -eq 0) {
                    break
                }
                if ($rawName -eq 0) {
                    throw "Malformed PE delay-import descriptor missing DLL name at offset $off"
                }
                if (($attrs -band 1) -ne 0) {
                    $nameRva = $rawName
                } else {
                    if ([uint64]$rawName -lt $imageBase) {
                        throw "Invalid PE delay-import VA: 0x$($rawName.ToString('X'))"
                    }
                    $nameRva = [uint32]([uint64]$rawName - $imageBase)
                }
                $nameOff = Convert-RvaToOffset $nameRva
                if ($nameOff -lt 0) {
                    throw "Invalid PE delay-import DLL name RVA: 0x$($nameRva.ToString('X'))"
                }
                $dllName = Read-AsciiZ $nameOff
                $delayDlls += $dllName
                Assert-AllowedDll $dllName 'delay import'
                $off += 32
            }
        }
    }

    $sha256 = (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    $stdDisplay = if ($stdDlls.Count -gt 0) { $stdDlls -join ', ' } else { 'none' }
    $delayDisplay = if ($delayDlls.Count -gt 0) { $delayDlls -join ', ' } else { 'none' }
    Write-Host "==> Provenance summary:"
    Write-Host "    Artifact:   $Path"
    Write-Host "    Size:       $($bytes.Length) bytes"
    Write-Host "    Subsystem:  $subsystem (IMAGE_SUBSYSTEM_WINDOWS_GUI)"
    Write-Host "    SHA-256:    $sha256"
    Write-Host "    DLLs:       $stdDisplay"
    Write-Host "    Delay DLLs: $delayDisplay"
}

$resolvedCheckPe = ''
if ($CheckPePath) {
    $resolvedCheckPe = (Resolve-Path -LiteralPath $CheckPePath).Path
}

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

try {
    if ($resolvedCheckPe) {
        Test-PortablePe -Path $resolvedCheckPe
        return
    }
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
    Test-PortablePe -Path $exePath
}
finally {
    Pop-Location
}
