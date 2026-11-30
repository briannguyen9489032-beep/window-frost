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
        if ($rSize -eq 0 -or [int64]$rOff -ge $bytes.Length) {
            $mappedRawSize = [int64]0
        } else {
            $availRaw = [Math]::Min([int64]$rSize, [int64]$bytes.Length - [int64]$rOff)
            $mappedRawSize = if ($vSize -gt 0) { [Math]::Min([int64]$vSize, $availRaw) } else { $availRaw }
        }
        $sections += [PSCustomObject]@{
            VA            = [int64]$va
            RawOffset     = [int64]$rOff
            MappedRawSize = [int64]$mappedRawSize
            RawEnd        = [int64]$rOff + [int64]$mappedRawSize
        }
    }

    function Resolve-MappedRva([uint32]$rva) {
        $rva64 = [int64]$rva
        foreach ($sec in $sections) {
            if ($sec.MappedRawSize -gt 0 -and $rva64 -ge $sec.VA -and $rva64 -lt ($sec.VA + $sec.MappedRawSize)) {
                $rel = $rva64 - $sec.VA
                return [PSCustomObject]@{
                    Offset = [int]($sec.RawOffset + $rel)
                    End    = [int]$sec.RawEnd
                }
            }
        }
        return $null
    }

    function Test-AllZero([int]$offset, [int]$length) {
        for ($j = 0; $j -lt $length; $j++) {
            if ($bytes[$offset + $j] -ne 0) {
                return $false
            }
        }
        return $true
    }

    function Read-AsciiZ([uint32]$rva, [string]$kind) {
        $loc = Resolve-MappedRva $rva
        if ($null -eq $loc) {
            throw "Invalid PE $kind DLL name RVA: 0x$($rva.ToString('X'))"
        }
        $end = $loc.Offset
        while ($end -lt $loc.End -and $bytes[$end] -ne 0) {
            $end++
        }
        if ($end -ge $loc.End) {
            throw "Unterminated PE $kind DLL name at RVA 0x$($rva.ToString('X')) in $Path"
        }
        if ($end -eq $loc.Offset) {
            throw "Empty PE $kind DLL name at RVA 0x$($rva.ToString('X')) in $Path"
        }
        return [System.Text.Encoding]::ASCII.GetString($bytes, $loc.Offset, $end - $loc.Offset)
    }

    function Assert-AllowedDll([string]$dllName, [string]$kind) {
        if ($dllName -match '^(?i)(vcruntime|msvcp|msvcr|ucrtbase|api-ms-win-crt)') {
            throw "Dynamic CRT dependency ($kind) forbidden for portable binary: $dllName"
        }
        if ($dllName -match '^(?i)(wininet|ws2_32|wsock32|dnsapi|mswsock|urlmon|webio|iphlpapi|cryptnet)(\.dll)?$') {
            throw "Unsanctioned network DLL dependency ($kind) forbidden for portable binary: $dllName (only winhttp.dll is permitted for HTTPS release update checks)"
        }
    }

    $stdDlls = @()
    if ($numDataDirs -gt 1) {
        $importRva = [System.BitConverter]::ToUInt32($bytes, $dataDirOffset + (1 * 8))
        if ($importRva -ne 0) {
            $importLoc = Resolve-MappedRva $importRva
            if ($null -eq $importLoc -or ($importLoc.Offset + 20) -gt $importLoc.End) {
                throw "Invalid PE import directory RVA: 0x$($importRva.ToString('X'))"
            }
            $off = $importLoc.Offset
            while ($true) {
                if (($off + 20) -gt $importLoc.End) {
                    throw "Truncated PE import descriptor table at offset $off (exceeds mapped section)"
                }
                if (Test-AllZero $off 20) {
                    break
                }
                $nameRva = [System.BitConverter]::ToUInt32($bytes, $off + 12)
                if ($nameRva -eq 0) {
                    throw "Malformed PE import descriptor missing DLL name at offset $off"
                }
                $dllName = Read-AsciiZ $nameRva 'standard import'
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
            $delayLoc = Resolve-MappedRva $delayRva
            if ($null -eq $delayLoc -or ($delayLoc.Offset + 32) -gt $delayLoc.End) {
                throw "Invalid PE delay-import directory RVA: 0x$($delayRva.ToString('X'))"
            }
            $off = $delayLoc.Offset
            while ($true) {
                if (($off + 32) -gt $delayLoc.End) {
                    throw "Truncated PE delay-import descriptor table at offset $off (exceeds mapped section)"
                }
                if (Test-AllZero $off 32) {
                    break
                }
                $attrs = [System.BitConverter]::ToUInt32($bytes, $off + 0)
                $rawName = [System.BitConverter]::ToUInt32($bytes, $off + 4)
                if ($rawName -eq 0) {
                    throw "Malformed PE delay-import descriptor missing DLL name at offset $off"
                }
                if (($attrs -band 1) -ne 0) {
                    $nameRva = $rawName
                } else {
                    if ([uint64]$rawName -lt $imageBase) {
                        throw "Invalid PE delay-import VA: 0x$($rawName.ToString('X'))"
                    }
                    $delta = [uint64]$rawName - $imageBase
                    if ($delta -gt [uint32]::MaxValue) {
                        throw "Invalid PE delay-import VA overflow: 0x$($rawName.ToString('X'))"
                    }
                    $nameRva = [uint32]$delta
                }
                $dllName = Read-AsciiZ $nameRva 'delay import'
                $delayDlls += $dllName
                Assert-AllowedDll $dllName 'delay import'
                $off += 32
            }
        }
    }

    if ($numDataDirs -le 2) {
        throw "Missing PE resource directory (DataDirectory count $numDataDirs) in $Path"
    }
    $resRva = [System.BitConverter]::ToUInt32($bytes, $dataDirOffset + (2 * 8))
    $resSize = [System.BitConverter]::ToUInt32($bytes, $dataDirOffset + (2 * 8) + 4)
    if ($resRva -eq 0 -or $resSize -lt 16) {
        throw "Missing PE RT_MANIFEST resource directory in $Path"
    }
    $resRootLoc = Resolve-MappedRva $resRva
    if ($null -eq $resRootLoc) {
        throw "Invalid PE resource directory RVA: 0x$($resRva.ToString('X')) in $Path"
    }

    $resHighBit = 0x80000000L
    $resOffsetMask = 0x7FFFFFFFL

    function Resolve-ResourceRel([int64]$relOffset) {
        $targetRva64 = [int64]$resRva + $relOffset
        if ($relOffset -lt 0 -or $targetRva64 -gt [uint32]::MaxValue) {
            throw "PE resource offset overflow: 0x$($relOffset.ToString('X')) in $Path"
        }
        $loc = Resolve-MappedRva ([uint32]$targetRva64)
        if ($null -eq $loc) {
            throw "Invalid PE resource table offset 0x$($relOffset.ToString('X')) in $Path"
        }
        return $loc
    }

    function Read-ResourceEntries([int64]$relOffset) {
        $loc = Resolve-ResourceRel $relOffset
        if (($loc.Offset + 16) -gt $loc.End) {
            throw "Truncated PE resource directory header at offset 0x$($relOffset.ToString('X')) in $Path"
        }
        $numNamed = [int][System.BitConverter]::ToUInt16($bytes, $loc.Offset + 12)
        $numId = [int][System.BitConverter]::ToUInt16($bytes, $loc.Offset + 14)
        $totalEntries = $numNamed + $numId
        if (($loc.Offset + 16 + ($totalEntries * 8)) -gt $loc.End) {
            throw "Truncated PE resource directory entries at offset 0x$($relOffset.ToString('X')) in $Path"
        }
        $entries = [System.Collections.Generic.List[object]]::new()
        for ($idx = 0; $idx -lt $totalEntries; $idx++) {
            $eOff = $loc.Offset + 16 + ($idx * 8)
            $entries.Add([PSCustomObject]@{
                NameOrId     = [int64][System.BitConverter]::ToUInt32($bytes, $eOff + 0)
                OffsetToData = [int64][System.BitConverter]::ToUInt32($bytes, $eOff + 4)
            })
        }
        return ,$entries
    }

    $manifestTexts = [System.Collections.Generic.List[string]]::new()

    function Collect-ManifestPayloads([int64]$relOffset, [bool]$isSubdir, [int]$depth) {
        if ($depth -gt 8) {
            throw "Exceeded maximum PE resource directory depth in $Path"
        }
        if ($isSubdir) {
            $entries = Read-ResourceEntries $relOffset
            foreach ($entry in $entries) {
                $childIsSubdir = ($entry.OffsetToData -band $resHighBit) -ne 0
                $childRel = $entry.OffsetToData -band $resOffsetMask
                Collect-ManifestPayloads $childRel $childIsSubdir ($depth + 1)
            }
            return
        }

        $dataEntryLoc = Resolve-ResourceRel $relOffset
        if (($dataEntryLoc.Offset + 16) -gt $dataEntryLoc.End) {
            throw "Truncated PE resource data entry at offset 0x$($relOffset.ToString('X')) in $Path"
        }
        $dataRva = [System.BitConverter]::ToUInt32($bytes, $dataEntryLoc.Offset + 0)
        $dataSize = [System.BitConverter]::ToUInt32($bytes, $dataEntryLoc.Offset + 4)
        if ($dataRva -eq 0 -or $dataSize -eq 0) {
            throw "Empty PE RT_MANIFEST resource data entry in $Path"
        }
        $payloadLoc = Resolve-MappedRva $dataRva
        if ($null -eq $payloadLoc -or ([int64]$payloadLoc.Offset + [int64]$dataSize) -gt [int64]$payloadLoc.End) {
            throw "Invalid or truncated PE RT_MANIFEST payload RVA 0x$($dataRva.ToString('X')) in $Path"
        }
        $pOff = $payloadLoc.Offset
        $pLen = [int]$dataSize
        if ($pLen -ge 2 -and $bytes[$pOff] -eq 0xFF -and $bytes[$pOff + 1] -eq 0xFE) {
            $decoded = [System.Text.Encoding]::Unicode.GetString($bytes, $pOff + 2, $pLen - 2)
        } elseif ($pLen -ge 2 -and $bytes[$pOff] -eq 0xFE -and $bytes[$pOff + 1] -eq 0xFF) {
            $decoded = [System.Text.Encoding]::BigEndianUnicode.GetString($bytes, $pOff + 2, $pLen - 2)
        } elseif ($pLen -ge 3 -and $bytes[$pOff] -eq 0xEF -and $bytes[$pOff + 1] -eq 0xBB -and $bytes[$pOff + 2] -eq 0xBF) {
            $decoded = [System.Text.Encoding]::UTF8.GetString($bytes, $pOff + 3, $pLen - 3)
        } else {
            $decoded = [System.Text.Encoding]::UTF8.GetString($bytes, $pOff, $pLen)
        }
        $manifestTexts.Add($decoded)
    }

    $rootEntries = Read-ResourceEntries 0
    foreach ($rootEntry in $rootEntries) {
        if ((($rootEntry.NameOrId -band $resHighBit) -eq 0) -and ($rootEntry.NameOrId -eq 24)) {
            $childIsSubdir = ($rootEntry.OffsetToData -band $resHighBit) -ne 0
            $childRel = $rootEntry.OffsetToData -band $resOffsetMask
            Collect-ManifestPayloads $childRel $childIsSubdir 1
        }
    }

    if ($manifestTexts.Count -eq 0) {
        throw "Missing PE RT_MANIFEST (type 24) resource in $Path"
    }
    $hasRequiredManifest = $false
    foreach ($manifestText in $manifestTexts) {
        if ($manifestText.Contains('Microsoft.Windows.Common-Controls') -and $manifestText.Contains('PerMonitorV2')) {
            $hasRequiredManifest = $true
            break
        }
    }
    if (-not $hasRequiredManifest) {
        throw "PE RT_MANIFEST resource missing required Microsoft.Windows.Common-Controls or PerMonitorV2 declaration in $Path"
    }

    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hashBytes = $sha.ComputeHash($bytes)
    }
    finally {
        $sha.Dispose()
    }
    $sha256 = ([System.BitConverter]::ToString($hashBytes) -replace '-', '').ToLowerInvariant()
    $stdDisplay = if ($stdDlls.Count -gt 0) { $stdDlls -join ', ' } else { 'none' }
    $delayDisplay = if ($delayDlls.Count -gt 0) { $delayDlls -join ', ' } else { 'none' }
    Write-Host "==> Provenance summary:"
    Write-Host "    Artifact:   $Path"
    Write-Host "    Size:       $($bytes.Length) bytes"
    Write-Host "    Subsystem:  $subsystem (IMAGE_SUBSYSTEM_WINDOWS_GUI)"
    Write-Host "    Manifest:   RT_MANIFEST (Common-Controls + PerMonitorV2)"
    Write-Host "    SHA-256:    $sha256"
    Write-Host "    DLLs:       $stdDisplay"
    Write-Host "    Delay DLLs: $delayDisplay"
}

$resolvedCheckPe = ''
if ($CheckPePath) {
    $resolvedCheckPe = (Get-Item -LiteralPath $CheckPePath).FullName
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
        $packages = @('wf-core', 'wf-sim', 'wf-render', 'wf-win32', 'wf-cli', 'wf-app')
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
