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
        [string[]]$DelayDlls = @()
    )

    # 0x000..0x1FF: DOS + PE32+ + 1 section header (.rdata)
    # 0x200..0x2FF (RVA 0x1000): Standard Import Descriptors
    # 0x300..0x3FF (RVA 0x1100): Delay Import Descriptors
    # 0x400..0x5FF (RVA 0x1200): ASCIIZ DLL names
    $bytes = New-Object byte[] 0x600
    Initialize-PeHeader $bytes 1
    Write-SectionHeader $bytes 0 '.rdata' 0x400 0x1000 0x400 0x200

    $dataDir = 0x98 + 112
    $script:strFileOff = 0x400
    $script:strRvaBase = 0x1200

    function Add-DllString([string]$name) {
        $ascii = [System.Text.Encoding]::ASCII.GetBytes($name)
        $rva = [uint32]($script:strRvaBase + ($script:strFileOff - 0x400))
        if (($script:strFileOff + $ascii.Length + 1) -gt $bytes.Length) {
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

    Write-Host "==> test-verify.ps1 passed (8/8 PE fixture assertions)"
}
finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force
    }
}
