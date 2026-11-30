$ErrorActionPreference = 'Stop'

$verifyScript = Join-Path $PSScriptRoot 'verify.ps1'
$shellExe = (Get-Process -Id $PID).Path
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("wf-verify-test-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

function Write-U16([byte[]]$buf, [int]$off, [uint16]$val) {
    [Array]::Copy([System.BitConverter]::GetBytes($val), 0, $buf, $off, 2)
}

function Write-U32([byte[]]$buf, [int]$off, [uint32]$val) {
    [Array]::Copy([System.BitConverter]::GetBytes($val), 0, $buf, $off, 4)
}

function Write-U64([byte[]]$buf, [int]$off, [uint64]$val) {
    [Array]::Copy([System.BitConverter]::GetBytes($val), 0, $buf, $off, 8)
}

function Get-BytesSha256([byte[]]$bytes) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha.ComputeHash($bytes)
    }
    finally {
        $sha.Dispose()
    }
    return ([System.BitConverter]::ToString($hash) -replace '-', '').ToLowerInvariant()
}

function Initialize-PeHeader([byte[]]$bytes, [uint16]$numSections) {
    $bytes[0] = 0x4D # 'M'
    $bytes[1] = 0x5A # 'Z'
    Write-U32 $bytes 0x3C 0x80

    $bytes[0x80] = 0x50 # 'P'
    $bytes[0x81] = 0x45 # 'E'

    $coff = 0x84
    Write-U16 $bytes ($coff + 0) 0x8664       # AMD64
    Write-U16 $bytes ($coff + 2) $numSections # NumberOfSections
    Write-U16 $bytes ($coff + 16) 240         # SizeOfOptionalHeader

    $opt = 0x98
    Write-U16 $bytes ($opt + 0) 0x20B        # PE32+
    Write-U64 $bytes ($opt + 24) 0x140000000 # ImageBase
    Write-U16 $bytes ($opt + 68) 2           # IMAGE_SUBSYSTEM_WINDOWS_GUI
    Write-U32 $bytes ($opt + 108) 16         # NumberOfRvaAndSizes
}

function Write-SectionHeader([byte[]]$bytes, [int]$index, [string]$name, [uint32]$vSize, [uint32]$va, [uint32]$rSize, [uint32]$rOff) {
    $sec = 0x98 + 240 + ($index * 40)
    [System.Text.Encoding]::ASCII.GetBytes($name).CopyTo($bytes, $sec)
    Write-U32 $bytes ($sec + 8) $vSize
    Write-U32 $bytes ($sec + 12) $va
    Write-U32 $bytes ($sec + 16) $rSize
    Write-U32 $bytes ($sec + 20) $rOff
}

function New-PeFixture {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,
        [string[]]$StandardDlls = @(),
        [string[]]$DelayDlls = @(),
        [switch]$OmitManifest,
        [uint32]$ResourceTypeId = 24,
        [switch]$Utf16Manifest,
        [string]$ManifestText = @'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <asmv3:application><asmv3:windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2,PerMonitor</dpiAwareness></asmv3:windowsSettings></asmv3:application>
</assembly>
'@
    )

    # 0x000..0x1FF: DOS + PE32+ + section headers (.rdata, optional .rsrc)
    # 0x200..0x2FF (RVA 0x1000): Standard Import Descriptors
    # 0x300..0x3FF (RVA 0x1100): Delay Import Descriptors
    # 0x400..0x5FF (RVA 0x1200): ASCIIZ DLL names
    # 0x600..      (RVA 0x2000): Optional .rsrc resource tree + RT_MANIFEST payload
    $manifestBytes = if ($OmitManifest) {
        [byte[]]@()
    } elseif ($Utf16Manifest) {
        $bom = [byte[]]@(0xFF, 0xFE)
        $body = [System.Text.Encoding]::Unicode.GetBytes($ManifestText)
        [byte[]]($bom + $body)
    } else {
        [System.Text.Encoding]::UTF8.GetBytes($ManifestText)
    }
    $rsrcUsed = 0x58 + $manifestBytes.Length
    $rsrcAligned = if ($OmitManifest) { 0 } else { [int]([Math]::Ceiling($rsrcUsed / 512.0) * 512) }
    $bytes = New-Object byte[] (0x600 + $rsrcAligned)
    $numSections = if ($OmitManifest) { [uint16]1 } else { [uint16]2 }
    Initialize-PeHeader $bytes $numSections
    Write-SectionHeader $bytes 0 '.rdata' 0x400 0x1000 0x400 0x200
    if (-not $OmitManifest) {
        Write-SectionHeader $bytes 1 '.rsrc' ([uint32]$rsrcUsed) 0x2000 ([uint32]$rsrcAligned) 0x600
    }

    $dataDir = 0x98 + 112
    $script:strFileOff = 0x400
    $script:strRvaBase = 0x1200

    function Add-DllString([string]$name) {
        $ascii = [System.Text.Encoding]::ASCII.GetBytes($name)
        $rva = [uint32]($script:strRvaBase + ($script:strFileOff - 0x400))
        if (($script:strFileOff + $ascii.Length + 1) -gt 0x600) {
            throw "Fixture string buffer overflow"
        }
        [Array]::Copy($ascii, 0, $bytes, $script:strFileOff, $ascii.Length)
        $script:strFileOff += $ascii.Length + 1
        return $rva
    }

    if ($StandardDlls.Count -gt 0) {
        Write-U32 $bytes ($dataDir + (1 * 8)) 0x1000
        Write-U32 $bytes ($dataDir + (1 * 8) + 4) ([uint32](($StandardDlls.Count + 1) * 20))
        for ($i = 0; $i -lt $StandardDlls.Count; $i++) {
            $desc = 0x200 + ($i * 20)
            $nameRva = Add-DllString $StandardDlls[$i]
            Write-U32 $bytes ($desc + 12) $nameRva
            Write-U32 $bytes ($desc + 16) 0x1380
        }
    }

    if ($DelayDlls.Count -gt 0) {
        Write-U32 $bytes ($dataDir + (13 * 8)) 0x1100
        Write-U32 $bytes ($dataDir + (13 * 8) + 4) ([uint32](($DelayDlls.Count + 1) * 32))
        for ($i = 0; $i -lt $DelayDlls.Count; $i++) {
            $desc = 0x300 + ($i * 32)
            $nameRva = Add-DllString $DelayDlls[$i]
            Write-U32 $bytes ($desc + 0) 1       # DLAttrRva
            Write-U32 $bytes ($desc + 4) $nameRva
            Write-U32 $bytes ($desc + 8) 0x1390
            Write-U32 $bytes ($desc + 12) 0x13A0
        }
    }

    if (-not $OmitManifest) {
        $rsrcOff = 0x600
        $rsrcRva = 0x2000
        Write-U32 $bytes ($dataDir + (2 * 8)) ([uint32]$rsrcRva)
        Write-U32 $bytes ($dataDir + (2 * 8) + 4) ([uint32]$rsrcUsed)

        # Level 1 (Type): 1 ID entry ($ResourceTypeId -> subdir at +0x18)
        Write-U16 $bytes ($rsrcOff + 0x00 + 14) 1
        Write-U32 $bytes ($rsrcOff + 0x10 + 0) $ResourceTypeId
        Write-U32 $bytes ($rsrcOff + 0x10 + 4) ([uint32](0x80000000L -bor 0x18L))

        # Level 2 (Name/ID): 1 ID entry (1 -> subdir at +0x30)
        Write-U16 $bytes ($rsrcOff + 0x18 + 14) 1
        Write-U32 $bytes ($rsrcOff + 0x28 + 0) 1
        Write-U32 $bytes ($rsrcOff + 0x28 + 4) ([uint32](0x80000000L -bor 0x30L))

        # Level 3 (Language): 1 ID entry (1033 -> data entry at +0x48)
        Write-U16 $bytes ($rsrcOff + 0x30 + 14) 1
        Write-U32 $bytes ($rsrcOff + 0x40 + 0) 1033
        Write-U32 $bytes ($rsrcOff + 0x40 + 4) 0x48

        # IMAGE_RESOURCE_DATA_ENTRY at +0x48 pointing to payload RVA ($rsrcRva + 0x58)
        Write-U32 $bytes ($rsrcOff + 0x48 + 0) ([uint32]($rsrcRva + 0x58))
        Write-U32 $bytes ($rsrcOff + 0x48 + 4) ([uint32]$manifestBytes.Length)
        Write-U32 $bytes ($rsrcOff + 0x48 + 8) 65001
        [Array]::Copy($manifestBytes, 0, $bytes, $rsrcOff + 0x58, $manifestBytes.Length)
    }

    [System.IO.File]::WriteAllBytes($Path, $bytes)
}

function New-TwoSectionBleedPe {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,
        [Parameter(Mandatory = $true)]
        [ValidateSet('NameBleed', 'TableBleed')]
        [string]$Mode
    )

    # .rdata: VA 0x1000..0x11FF, Raw 0x200..0x3FF
    # .text:  VA 0x2000..0x21FF, Raw 0x400..0x5FF (zeros; adjacent to .rdata)
    $bytes = New-Object byte[] 0x600
    Initialize-PeHeader $bytes 2
    Write-SectionHeader $bytes 0 '.rdata' 0x200 0x1000 0x200 0x200
    Write-SectionHeader $bytes 1 '.text' 0x200 0x2000 0x200 0x400

    $dataDir = 0x98 + 112
    if ($Mode -eq 'NameBleed') {
        Write-U32 $bytes ($dataDir + (1 * 8)) 0x1000
        Write-U32 $bytes ($dataDir + (1 * 8) + 4) 40
        Write-U32 $bytes (0x200 + 12) 0x11F8
        Write-U32 $bytes (0x200 + 16) 0x1080
        # Fill final 8 bytes of .rdata (0x3F8..0x3FF) without NUL; 0x400 in .text is 0x00.
        [System.Text.Encoding]::ASCII.GetBytes('KERNEL32').CopyTo($bytes, 0x3F8)
    } else {
        $dllBytes = [System.Text.Encoding]::ASCII.GetBytes("KERNEL32.dll`0")
        [Array]::Copy($dllBytes, 0, $bytes, 0x200, $dllBytes.Length)
        Write-U32 $bytes ($dataDir + (1 * 8)) 0x11EC
        Write-U32 $bytes ($dataDir + (1 * 8) + 4) 40
        # Descriptor fits exactly in 0x3EC..0x3FF; 20-byte zero terminator sits in .text (0x400..0x413).
        Write-U32 $bytes (0x3EC + 12) 0x1000
        Write-U32 $bytes (0x3EC + 16) 0x1080
    }

    [System.IO.File]::WriteAllBytes($Path, $bytes)
}

function Invoke-VerifyCheck([string]$ExePath) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $output = & $shellExe -NoProfile -ExecutionPolicy Bypass -File $verifyScript -CheckPePath $ExePath 2>&1
        $code = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $prev
    }
    $text = ($output | ForEach-Object { $_.ToString() }) -join "`n"
    return [PSCustomObject]@{ ExitCode = $code; Output = $text }
}

function Assert-VerifyFailure([string]$ExePath, [string]$Pattern, [string]$CaseName) {
    $res = Invoke-VerifyCheck $ExePath
    if ($res.ExitCode -eq 0) {
        throw "Expected $CaseName to fail, but it passed"
    }
    if ($res.Output -notmatch $Pattern) {
        throw "Expected $CaseName output to match /$Pattern/, got:`n$($res.Output)"
    }
}

try {
    # 1. Clean binary passes and logs Delay DLLs
    $cleanExe = Join-Path $tempDir 'clean.exe'
    New-PeFixture -Path $cleanExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('USER32.dll')
    $cleanRes = Invoke-VerifyCheck $cleanExe
    if ($cleanRes.ExitCode -ne 0) {
        throw "Expected clean PE fixture to pass, exited $($cleanRes.ExitCode):`n$($cleanRes.Output)"
    }
    if ($cleanRes.Output -notmatch 'Delay DLLs:\s+USER32\.dll') {
        throw "Expected clean PE provenance output to list Delay DLLs: USER32.dll, got:`n$($cleanRes.Output)"
    }

    # 2. Delay-loaded CRT rejected
    $delayCrtExe = Join-Path $tempDir 'delay_crt.exe'
    New-PeFixture -Path $delayCrtExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('ucrtbase.dll')
    Assert-VerifyFailure $delayCrtExe 'ucrtbase\.dll' 'delay-loaded ucrtbase.dll'

    # 3. Standard CRT rejected
    $stdCrtExe = Join-Path $tempDir 'std_crt.exe'
    New-PeFixture -Path $stdCrtExe -StandardDlls @('KERNEL32.dll', 'VCRUNTIME140.dll')
    Assert-VerifyFailure $stdCrtExe 'VCRUNTIME140\.dll' 'standard VCRUNTIME140.dll'

    # 4. Non-zero standard descriptor with Name == 0 cannot terminate table early
    $badStdTerm = Join-Path $tempDir 'bad_std_term.exe'
    $bytes = New-Object byte[] 0x600
    Initialize-PeHeader $bytes 1
    Write-SectionHeader $bytes 0 '.rdata' 0x400 0x1000 0x400 0x200
    $dataDir = 0x98 + 112
    Write-U32 $bytes ($dataDir + (1 * 8)) 0x1000
    Write-U32 $bytes ($dataDir + (1 * 8) + 4) 40
    Write-U32 $bytes (0x200 + 16) 0x1380 # FirstThunk != 0, Name == 0
    [System.IO.File]::WriteAllBytes($badStdTerm, $bytes)
    Assert-VerifyFailure $badStdTerm 'Malformed PE import descriptor' 'non-zero standard descriptor missing Name'

    # 5. Non-zero delay descriptor with dwTimeStamp != 0 and rawName == 0 cannot terminate early
    $badDelayTerm = Join-Path $tempDir 'bad_delay_term.exe'
    $bytes = New-Object byte[] 0x600
    Initialize-PeHeader $bytes 1
    Write-SectionHeader $bytes 0 '.rdata' 0x400 0x1000 0x400 0x200
    $dataDir = 0x98 + 112
    Write-U32 $bytes ($dataDir + (13 * 8)) 0x1100
    Write-U32 $bytes ($dataDir + (13 * 8) + 4) 64
    Write-U32 $bytes (0x300 + 28) 1 # dwTimeStamp != 0, first 28 bytes zero
    [System.IO.File]::WriteAllBytes($badDelayTerm, $bytes)
    Assert-VerifyFailure $badDelayTerm 'Malformed PE delay-import descriptor' 'non-zero delay descriptor missing Name'

    # 6. DLL name cannot bleed into next raw section for NUL terminator
    $nameBleedExe = Join-Path $tempDir 'name_bleed.exe'
    New-TwoSectionBleedPe -Path $nameBleedExe -Mode 'NameBleed'
    Assert-VerifyFailure $nameBleedExe 'Unterminated PE standard import DLL name' 'DLL name bleeding across section boundary'

    # 7. Import descriptor table walk cannot bleed into next raw section for terminator
    $tableBleedExe = Join-Path $tempDir 'table_bleed.exe'
    New-TwoSectionBleedPe -Path $tableBleedExe -Mode 'TableBleed'
    Assert-VerifyFailure $tableBleedExe 'Truncated PE import descriptor table' 'import descriptor table bleeding across section boundary'

    # 8. Wildcard characters in PE path hash exact inspected file, never sibling match
    $plainExe = Join-Path $tempDir 'valid1.exe'
    $bracketExe = Join-Path $tempDir 'valid[1].exe'
    New-PeFixture -Path $plainExe -StandardDlls @('KERNEL32.dll')
    New-PeFixture -Path $bracketExe -StandardDlls @('KERNEL32.dll', 'USER32.dll')
    $plainHash = Get-BytesSha256 ([System.IO.File]::ReadAllBytes($plainExe))
    $bracketHash = Get-BytesSha256 ([System.IO.File]::ReadAllBytes($bracketExe))
    $wildRes = Invoke-VerifyCheck $bracketExe
    if ($wildRes.ExitCode -ne 0) {
        throw "Expected wildcard-named PE fixture to pass, exited $($wildRes.ExitCode):`n$($wildRes.Output)"
    }
    if ($wildRes.Output -notmatch [regex]::Escape($bracketHash)) {
        throw "Expected hash $bracketHash for valid[1].exe, got:`n$($wildRes.Output)"
    }
    if ($wildRes.Output -match [regex]::Escape($plainHash)) {
        throw "Hash unexpectedly matched sibling valid1.exe ($plainHash)"
    }

    # 9. PE missing resource directory / RT_MANIFEST rejected
    $noManifestExe = Join-Path $tempDir 'no_manifest.exe'
    New-PeFixture -Path $noManifestExe -StandardDlls @('KERNEL32.dll') -OmitManifest
    Assert-VerifyFailure $noManifestExe 'Missing PE RT_MANIFEST' 'PE missing RT_MANIFEST resource directory'

    # 10. PE with non-manifest resource type only rejected
    $wrongResTypeExe = Join-Path $tempDir 'wrong_res_type.exe'
    New-PeFixture -Path $wrongResTypeExe -StandardDlls @('KERNEL32.dll') -ResourceTypeId 16
    Assert-VerifyFailure $wrongResTypeExe 'Missing PE RT_MANIFEST \(type 24\)' 'PE missing RT_MANIFEST type 24 entry'

    # 11. PE with RT_MANIFEST missing PerMonitorV2 rejected
    $incompleteManifestExe = Join-Path $tempDir 'incomplete_manifest.exe'
    New-PeFixture -Path $incompleteManifestExe -StandardDlls @('KERNEL32.dll') -ManifestText '<assembly><assemblyIdentity name="Microsoft.Windows.Common-Controls"/></assembly>'
    Assert-VerifyFailure $incompleteManifestExe 'missing required Microsoft\.Windows\.Common-Controls or PerMonitorV2' 'PE RT_MANIFEST missing PerMonitorV2'

    # 12. PE with UTF-16LE BOM RT_MANIFEST payload accepted cleanly
    $utf16ManifestExe = Join-Path $tempDir 'utf16_manifest.exe'
    New-PeFixture -Path $utf16ManifestExe -StandardDlls @('KERNEL32.dll') -Utf16Manifest
    $utf16Res = Invoke-VerifyCheck $utf16ManifestExe
    if ($utf16Res.ExitCode -ne 0) {
        throw "Expected UTF-16LE manifest PE fixture to pass, exited $($utf16Res.ExitCode):`n$($utf16Res.Output)"
    }

    # 13. Sanctioned WinHTTP DLL import (release update checks) accepted cleanly
    $stdWinHttpExe = Join-Path $tempDir 'std_winhttp.exe'
    New-PeFixture -Path $stdWinHttpExe -StandardDlls @('KERNEL32.dll', 'WINHTTP.dll')
    $winHttpRes = Invoke-VerifyCheck $stdWinHttpExe
    if ($winHttpRes.ExitCode -ne 0) {
        throw "Expected sanitized WINHTTP.dll PE fixture to pass, exited $($winHttpRes.ExitCode):`n$($winHttpRes.Output)"
    }

    # 14. Delay-loaded unsanctioned networking DLL import rejected
    $delayNetExe = Join-Path $tempDir 'delay_net.exe'
    New-PeFixture -Path $delayNetExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('ws2_32.dll')
    Assert-VerifyFailure $delayNetExe 'Unsanctioned network DLL dependency.*ws2_32\.dll' 'delay-loaded ws2_32.dll'

    # 15. Lower-level Win11 HTTP transport DLL import rejected
    $webioExe = Join-Path $tempDir 'std_webio.exe'
    New-PeFixture -Path $webioExe -StandardDlls @('KERNEL32.dll', 'webio.dll')
    Assert-VerifyFailure $webioExe 'Unsanctioned network DLL dependency.*webio\.dll' 'standard webio.dll'

    # 16. Delay-loaded IP helper probing DLL import rejected
    $iphlpapiExe = Join-Path $tempDir 'delay_iphlpapi.exe'
    New-PeFixture -Path $iphlpapiExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('iphlpapi.dll')
    Assert-VerifyFailure $iphlpapiExe 'Unsanctioned network DLL dependency.*iphlpapi\.dll' 'delay-loaded iphlpapi.dll'

    # 17. Standard CryptNet URL retrieval DLL import rejected
    $cryptnetExe = Join-Path $tempDir 'std_cryptnet.exe'
    New-PeFixture -Path $cryptnetExe -StandardDlls @('KERNEL32.dll', 'cryptnet.dll')
    Assert-VerifyFailure $cryptnetExe 'Unsanctioned network DLL dependency.*cryptnet\.dll' 'standard cryptnet.dll'

    # 18. Standard WinINet networking DLL import rejected
    $wininetExe = Join-Path $tempDir 'std_wininet.exe'
    New-PeFixture -Path $wininetExe -StandardDlls @('KERNEL32.dll', 'WININET.dll')
    Assert-VerifyFailure $wininetExe 'Unsanctioned network DLL dependency.*WININET\.dll' 'standard WININET.dll'

    Write-Host "==> test-verify.ps1 passed (18/18 PE fixture assertions)"
}
finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force
    }
}

# The last negative fixture leaves its child exit code in $LASTEXITCODE.
exit 0
