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

    # DOS header
    $bytes[0] = 0x4D # 'M'
    $bytes[1] = 0x5A # 'Z'
    Write-U32 $bytes 0x3C 0x80

    # PE signature
    $bytes[0x80] = 0x50 # 'P'
    $bytes[0x81] = 0x45 # 'E'

    # COFF header at 0x84
    $coff = 0x84
    Write-U16 $bytes ($coff + 0) 0x8664 # AMD64
    Write-U16 $bytes ($coff + 2) 1      # NumberOfSections
    Write-U16 $bytes ($coff + 16) 240   # SizeOfOptionalHeader

    # Optional header (PE32+) at 0x98
    $opt = 0x98
    Write-U16 $bytes ($opt + 0) 0x20B          # PE32+
    Write-U64 $bytes ($opt + 24) 0x140000000   # ImageBase
    Write-U16 $bytes ($opt + 68) 2             # IMAGE_SUBSYSTEM_WINDOWS_GUI
    Write-U32 $bytes ($opt + 108) 16           # NumberOfRvaAndSizes

    $dataDir = $opt + 112
    # Section header (.rdata) at 0x188
    $sec = $opt + 240
    [System.Text.Encoding]::ASCII.GetBytes('.rdata').CopyTo($bytes, $sec)
    Write-U32 $bytes ($sec + 8) 0x400   # VirtualSize
    Write-U32 $bytes ($sec + 12) 0x1000 # VirtualAddress
    Write-U32 $bytes ($sec + 16) 0x400  # SizeOfRawData
    Write-U32 $bytes ($sec + 20) 0x200  # PointerToRawData

    $strFileOff = 0x400
    $strRvaBase = 0x1200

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

    $script:strFileOff = 0x400
    $script:strRvaBase = 0x1200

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

try {
    $cleanExe = Join-Path $tempDir 'clean.exe'
    New-PeFixture -Path $cleanExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('USER32.dll')
    $cleanRes = Invoke-VerifyCheck $cleanExe
    if ($cleanRes.ExitCode -ne 0) {
        throw "Expected clean PE fixture to pass, exited $($cleanRes.ExitCode):`n$($cleanRes.Output)"
    }
    if ($cleanRes.Output -notmatch 'Delay DLLs:\s+USER32\.dll') {
        throw "Expected clean PE provenance output to list Delay DLLs: USER32.dll, got:`n$($cleanRes.Output)"
    }

    $delayCrtExe = Join-Path $tempDir 'delay_crt.exe'
    New-PeFixture -Path $delayCrtExe -StandardDlls @('KERNEL32.dll') -DelayDlls @('ucrtbase.dll')
    $delayRes = Invoke-VerifyCheck $delayCrtExe
    if ($delayRes.ExitCode -eq 0) {
        throw "Expected delay-loaded ucrtbase.dll fixture to fail, but it passed"
    }
    if ($delayRes.Output -notmatch 'ucrtbase\.dll') {
        throw "Expected failure output to name ucrtbase.dll, got:`n$($delayRes.Output)"
    }

    $stdCrtExe = Join-Path $tempDir 'std_crt.exe'
    New-PeFixture -Path $stdCrtExe -StandardDlls @('KERNEL32.dll', 'VCRUNTIME140.dll')
    $stdRes = Invoke-VerifyCheck $stdCrtExe
    if ($stdRes.ExitCode -eq 0) {
        throw "Expected standard VCRUNTIME140.dll fixture to fail, but it passed"
    }
    if ($stdRes.Output -notmatch 'VCRUNTIME140\.dll') {
        throw "Expected failure output to name VCRUNTIME140.dll, got:`n$($stdRes.Output)"
    }

    Write-Host "==> test-verify.ps1 passed (3/3 PE fixture assertions)"
}
finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force
    }
}
