[CmdletBinding()]
param(
    [switch]$Init,
    [switch]$Finalize,
    [string]$RootDir = "",
    [string]$RunDir = "",
    [string]$Profile = "",
    [string]$Mode = "",
    [string]$Console = "",
    [string]$Output = "",
    [string]$HwBvh = "",
    [string]$VesperExe = "",
    [int]$ExitCode = 0
)

$ErrorActionPreference = "Stop"

function Get-Percentile {
    param([double[]]$Sorted, [double]$Percent)
    if (-not $Sorted -or $Sorted.Count -eq 0) { return 0.0 }
    if ($Sorted.Count -eq 1) { return [math]::Round($Sorted[0], 3) }
    $pos = ($Percent / 100.0) * ($Sorted.Count - 1)
    $lo = [int][math]::Floor($pos)
    $hi = [math]::Min($lo + 1, $Sorted.Count - 1)
    $frac = $pos - $lo
    $val = $Sorted[$lo] * (1.0 - $frac) + $Sorted[$hi] * $frac
    return [math]::Round($val, 3)
}

function Get-Median {
    param([double[]]$Values)
    if (-not $Values -or $Values.Count -eq 0) { return 0.0 }
    $sorted = @($Values | Sort-Object)
    return [math]::Round((Get-Percentile -Sorted $sorted -Percent 50.0), 2)
}

function Get-Mean {
    param([double[]]$Values)
    if (-not $Values -or $Values.Count -eq 0) { return 0.0 }
    $sum = 0.0
    foreach ($v in $Values) { $sum += $v }
    return [math]::Round(($sum / $Values.Count), 2)
}

function Resolve-VesperExe {
    param([string]$RootPath, [string]$PreferredExe)
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($PreferredExe) { $candidates.Add($PreferredExe) }
    if ($RootPath) {
        $candidates.Add((Join-Path $RootPath "target\release\vesper.exe"))
        $candidates.Add((Join-Path $RootPath "target\diag\vesper.exe"))
        $candidates.Add((Join-Path $RootPath "vesper.exe"))
    }
    $candidates.Add((Join-Path $PSScriptRoot "vesper.exe"))
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) {
            return (Resolve-Path $c).Path
        }
    }
    return $null
}

function Protect-TelemetryText {
    param(
        [string]$Text,
        [string]$RootPath = "",
        [string]$RunPath = ""
    )
    if (-not $Text) { return $Text }
    $out = $Text

    $pathTokens = @(
        @{ Val = $env:VESPER_GAME_DIR; Tag = "<GAME_DIR>" },
        @{ Val = $env:VESPER_CONFIG; Tag = "<CONFIG_DIR>" },
        @{ Val = $env:VESPER_CACHE_DIR; Tag = "<CACHE_DIR>" },
        @{ Val = $env:VESPER_DATA_DIR; Tag = "<DATA_DIR>" },
        @{ Val = $env:VESPER_FIDELITYFX_DIR; Tag = "<FIDELITYFX_DIR>" },
        @{ Val = $RunPath; Tag = "<RUN_DIR>" },
        @{ Val = $RootPath; Tag = "<VESPER_ROOT>" },
        @{ Val = $env:LOCALAPPDATA; Tag = "<LOCALAPPDATA>" },
        @{ Val = $env:APPDATA; Tag = "<APPDATA>" },
        @{ Val = $env:TEMP; Tag = "<TEMP>" },
        @{ Val = $env:TMP; Tag = "<TEMP>" },
        @{ Val = $env:USERPROFILE; Tag = "<USERPROFILE>" }
    )
    foreach ($tok in $pathTokens) {
        if ($tok.Val -and $tok.Val.Trim().Length -gt 0) {
            $rx = [regex]::Escape($tok.Val.Trim())
            $out = [regex]::Replace($out, $rx, $tok.Tag, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
        }
    }

    $out = [regex]::Replace($out, '(?i)([A-Za-z]:)?\\Users\\[^\\\/\r\n"'']+', '\Users\<user>')
    $out = [regex]::Replace($out, '(?i)([A-Za-z]:)?/Users/[^/\r\n"'']+', '/Users/<user>')
    if ($env:USERNAME -and $env:USERNAME.Length -gt 1) {
        $rxUser = [regex]::Escape($env:USERNAME)
        $out = [regex]::Replace($out, "(?i)(?<=\\|/)$rxUser(?=\\|/|$)", "<user>")
    }
    return $out
}

function Get-HostHardware {
    $hostInfo = [ordered]@{}
    try {
        $cpu = Get-CimInstance Win32_Processor -ErrorAction Stop | Select-Object -First 1
        if ($cpu) {
            $hostInfo["cpu"] = [ordered]@{
                name = ($cpu.Name -as [string]).Trim()
                cores = $cpu.NumberOfCores
                threads = $cpu.NumberOfLogicalProcessors
            }
        }
    } catch {}
    try {
        $dimms = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction Stop)
        if ($dimms.Count -gt 0) {
            $totalBytes = 0L
            $speeds = New-Object System.Collections.Generic.List[int]
            foreach ($d in $dimms) {
                $totalBytes += [int64]$d.Capacity
                $spd = if ($d.ConfiguredClockSpeed -gt 0) { [int]$d.ConfiguredClockSpeed } elseif ($d.Speed -gt 0) { [int]$d.Speed } else { 0 }
                if ($spd -gt 0) { $speeds.Add($spd) }
            }
            $hostInfo["ram"] = [ordered]@{
                total_gb = [math]::Round($totalBytes / 1GB, 2)
                dimms = $dimms.Count
                mhz = @($speeds | Select-Object -Unique)
            }
        }
    } catch {}
    try {
        $os = Get-CimInstance Win32_OperatingSystem -ErrorAction Stop | Select-Object -First 1
        if ($os) {
            $hostInfo["os"] = [ordered]@{
                caption = ($os.Caption -as [string]).Trim()
                build = $os.BuildNumber
                start_free_ram_mb = [math]::Round(($os.FreePhysicalMemory / 1024.0), 0)
            }
        }
    } catch {}
    try {
        $gpus = @(Get-CimInstance Win32_VideoController -ErrorAction Stop | ForEach-Object {
            [ordered]@{
                name = ($_.Name -as [string]).Trim()
                driver = ($_.DriverVersion -as [string]).Trim()
            }
        })
        if ($gpus.Count -gt 0) {
            $hostInfo["gpus"] = $gpus
        }
    } catch {}
    return $hostInfo
}

if ($Init) {
    if (-not $RootDir) {
        $RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
    } else {
        $RootDir = (Resolve-Path $RootDir).Path
    }

    $effectiveProfile = if ($Profile) { $Profile } elseif ($Mode) { $Mode } else { "unknown" }
    $effectiveMode = if ($Mode) { $Mode } else { $effectiveProfile }

    $sha = "nogit"
    $branch = "unknown"
    $dirty = $false
    try {
        $gitSha = (& git -C $RootDir rev-parse --short=7 HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $gitSha) { $sha = $gitSha.Trim() }
        $gitBranch = (& git -C $RootDir rev-parse --abbrev-ref HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $gitBranch) { $branch = $gitBranch.Trim() }
        $gitStatus = (& git -C $RootDir status --porcelain 2>$null)
        if ($LASTEXITCODE -eq 0 -and $gitStatus) { $dirty = $true }
    } catch {}

    $exePath = Resolve-VesperExe -RootPath $RootDir -PreferredExe $VesperExe
    $exeSha = "missing"
    $exeSizeMb = 0.0
    $agilityDll = $false
    if ($exePath -and (Test-Path $exePath)) {
        $exeSha = (Get-FileHash $exePath -Algorithm SHA256).Hash.Substring(0, 16).ToLowerInvariant()
        $exeSizeMb = [math]::Round(((Get-Item $exePath).Length / 1MB), 2)
        $exeDir = Split-Path $exePath -Parent
        $agilityDll = (Test-Path (Join-Path $exeDir "D3D12\D3D12Core.dll")) -or (Test-Path (Join-Path $RootDir "target\release\D3D12\D3D12Core.dll"))
    } else {
        $agilityDll = Test-Path (Join-Path $RootDir "target\release\D3D12\D3D12Core.dll")
    }

    $runId = "$(Get-Date -Format 'yyyyMMdd-HHmmss')_$sha"
    $dir = Join-Path $RootDir "telemetry\runs\$runId"
    New-Item -ItemType Directory -Force -Path $dir | Out-Null

    $meta = [ordered]@{
        run_id = $runId
        profile = $effectiveProfile
        mode = $effectiveMode
        console = $Console
        output = $Output
        hw_bvh = $HwBvh
        started_utc = (Get-Date).ToUniversalTime().ToString("o")
        git = [ordered]@{
            sha = $sha
            branch = $branch
            dirty = $dirty
        }
        exe = [ordered]@{
            sha256_short = $exeSha
            size_mb = $exeSizeMb
        }
        agility_dll_present = $agilityDll
        host = (Get-HostHardware)
    }
    $meta | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $dir "meta.json") -Encoding UTF8
    Write-Output $dir
    exit 0
}

if ($Finalize) {
    if (-not $RunDir -or -not (Test-Path $RunDir)) {
        Write-Warning "Telemetry directory not found: $RunDir"
        exit 1
    }
    $RunDir = (Resolve-Path $RunDir).Path
    $runId = Split-Path $RunDir -Leaf
    if (-not $RootDir) {
        $RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
    } else {
        $RootDir = (Resolve-Path $RootDir).Path
    }

    $metaPath = Join-Path $RunDir "meta.json"
    $meta = $null
    if (Test-Path $metaPath) {
        try {
            $meta = Get-Content $metaPath -Raw -Encoding UTF8 | ConvertFrom-Json
        } catch {}
    }

    $resolvedProfile = if ($Profile) {
        $Profile
    } elseif ($meta -and $meta.PSObject.Properties["profile"] -and $meta.profile) {
        [string]$meta.profile
    } elseif ($meta -and $meta.PSObject.Properties["mode"] -and $meta.mode) {
        [string]$meta.mode
    } elseif ($Mode) {
        $Mode
    } else {
        "unknown"
    }

    $envPath = Join-Path $RunDir "env.txt"
    if (Test-Path $envPath) {
        $redactKeys = @(
            "VESPER_GAME_DIR",
            "VESPER_CONFIG",
            "VESPER_CACHE_DIR",
            "VESPER_DATA_DIR",
            "VESPER_FIDELITYFX_DIR",
            "VESPER_LOG_DIR",
            "VESPER_DUMP_DIR"
        )
        $sanitized = New-Object System.Collections.Generic.List[string]
        foreach ($line in (Get-Content $envPath -Encoding UTF8)) {
            $idx = $line.IndexOf("=")
            if ($idx -gt 0) {
                $k = $line.Substring(0, $idx).Trim()
                $v = $line.Substring($idx + 1).Trim()
                if ($k -eq "VESPER_FRAME_CSV") {
                    $sanitized.Add("$k=drive_frames.csv")
                } elseif (($k -in $redactKeys) -or ($k -match '_(DIR|PATH|FILE|EXE)$')) {
                    $sanitized.Add("$k=<redacted>")
                } else {
                    $cleanV = Protect-TelemetryText -Text $v -RootPath $RootDir -RunPath $RunDir
                    $sanitized.Add("$k=$cleanV")
                }
            } elseif ($line.Trim().Length -gt 0) {
                $sanitized.Add((Protect-TelemetryText -Text $line -RootPath $RootDir -RunPath $RunDir))
            }
        }
        $sanitized | Set-Content $envPath -Encoding UTF8
    }

    $csvPath = Join-Path $RunDir "drive_frames.csv"
    $csvStats = [ordered]@{ present = $false }
    if (Test-Path $csvPath) {
        $allMs = New-Object System.Collections.Generic.List[double]
        $gpMs = New-Object System.Collections.Generic.List[double]
        $gpTs = New-Object System.Collections.Generic.List[double]
        $gpPrep = New-Object System.Collections.Generic.List[double]
        $gpDraws = New-Object System.Collections.Generic.List[int]
        $physVals = New-Object System.Collections.Generic.List[int]

        $reader = [System.IO.StreamReader]::new($csvPath, [System.Text.Encoding]::UTF8)
        try {
            $null = $reader.ReadLine()
            while (-not $reader.EndOfStream) {
                $row = $reader.ReadLine()
                if (-not $row) { continue }
                $parts = $row.Split(",")
                if ($parts.Count -lt 5) { continue }
                $ts = 0.0; $fms = 0.0; $pms = 0.0; $draws = 0; $phys = 0
                if (-not [double]::TryParse($parts[0], [System.Globalization.NumberStyles]::Float, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$ts)) { continue }
                if (-not [double]::TryParse($parts[1], [System.Globalization.NumberStyles]::Float, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$fms)) { continue }
                [void][double]::TryParse($parts[2], [System.Globalization.NumberStyles]::Float, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$pms)
                [void][int]::TryParse($parts[3], [ref]$draws)
                [void][int]::TryParse($parts[4], [ref]$phys)

                $allMs.Add($fms)
                if ($phys -gt 0) { $physVals.Add($phys) }
                if ($draws -ge 200) {
                    $gpTs.Add($ts)
                    $gpMs.Add($fms)
                    $gpPrep.Add($pms)
                    $gpDraws.Add($draws)
                }
            }
        } finally {
            $reader.Dispose()
        }

        if ($allMs.Count -gt 0) {
            $useGameplay = ($gpMs.Count -gt 0)
            if ($useGameplay) { $scopeMs = $gpMs } else { $scopeMs = $allMs }
            $scopeCount = $scopeMs.Count
            $totalMs = 0.0
            $over33 = 0
            $over100 = 0
            foreach ($x in $scopeMs) {
                $totalMs += $x
                if ($x -gt 33.333) { $over33++ }
                if ($x -gt 100.0) { $over100++ }
            }

            $bestStreakCount = 0
            $bestStreakMs = 0.0
            $bestStreakStart = 0.0
            $curCount = 0
            $curMs = 0.0
            $curStart = 0.0
            for ($i = 0; $i -lt $scopeCount; $i++) {
                $x = $scopeMs[$i]
                $tsVal = if ($useGameplay) { $gpTs[$i] } else { 0.0 }
                if ($x -gt 100.0) {
                    if ($curCount -eq 0) { $curStart = $tsVal }
                    $curCount++
                    $curMs += $x
                    if ($curCount -gt $bestStreakCount -or ($curCount -eq $bestStreakCount -and $curMs -gt $bestStreakMs)) {
                        $bestStreakCount = $curCount
                        $bestStreakMs = $curMs
                        $bestStreakStart = $curStart
                    }
                } else {
                    $curCount = 0
                    $curMs = 0.0
                }
            }

            $sorted = $scopeMs.ToArray()
            [Array]::Sort($sorted)
            $p50 = Get-Percentile -Sorted $sorted -Percent 50.0
            $p95 = Get-Percentile -Sorted $sorted -Percent 95.0
            $p99 = Get-Percentile -Sorted $sorted -Percent 99.0
            $p999 = Get-Percentile -Sorted $sorted -Percent 99.9
            $maxMs = [math]::Round($sorted[$sorted.Count - 1], 2)

            $csvStats = [ordered]@{
                present = $true
                total_frames = $allMs.Count
                gameplay_frames = $gpMs.Count
                duration_s = [math]::Round($totalMs / 1000.0, 2)
                avg_fps = if ($totalMs -gt 0) { [math]::Round(($scopeCount * 1000.0 / $totalMs), 2) } else { 0.0 }
                p50_ms = $p50
                p50_fps = if ($p50 -gt 0) { [math]::Round((1000.0 / $p50), 2) } else { 0.0 }
                p95_ms = $p95
                p99_ms = $p99
                low_1pct_fps = if ($p99 -gt 0) { [math]::Round((1000.0 / $p99), 2) } else { 0.0 }
                p999_ms = $p999
                max_ms = $maxMs
                pct_gt_33ms = [math]::Round(($over33 * 100.0 / $scopeCount), 2)
                pct_gt_100ms = [math]::Round(($over100 * 100.0 / $scopeCount), 2)
                count_gt_100ms = $over100
                longest_streak_frames = $bestStreakCount
                longest_streak_ms = [math]::Round($bestStreakMs, 1)
                longest_streak_start_s = [math]::Round($bestStreakStart / 1000.0, 2)
                phys_free_start_mb = if ($physVals.Count -gt 0) { $physVals[0] } else { $null }
                phys_free_min_mb = if ($physVals.Count -gt 0) { ($physVals | Measure-Object -Minimum).Minimum } else { $null }
            }
        }
    }

    $logPath = Join-Path $RunDir "drive_telemetry.log"
    $logStats = [ordered]@{ present = $false }
    if (Test-Path $logPath) {
        $winFps = New-Object System.Collections.Generic.List[double]
        $winMs = New-Object System.Collections.Generic.List[double]
        $busyFast = New-Object System.Collections.Generic.List[double]
        $busySlow = New-Object System.Collections.Generic.List[double]
        $busyAll = New-Object System.Collections.Generic.List[double]
        $askOnce = New-Object System.Collections.Generic.List[double]
        $front = New-Object System.Collections.Generic.List[double]
        $deferred = New-Object System.Collections.Generic.List[double]
        $prelude = New-Object System.Collections.Generic.List[double]
        $cardBefore = New-Object System.Collections.Generic.List[double]
        $thinMs = New-Object System.Collections.Generic.List[double]
        $spins = New-Object System.Collections.Generic.List[int]
        $physMin = New-Object System.Collections.Generic.List[int]
        $wsList = New-Object System.Collections.Generic.List[int]
        $privList = New-Object System.Collections.Generic.List[int]
        $pfList = New-Object System.Collections.Generic.List[double]
        $errors = New-Object System.Collections.Generic.List[string]
        $maxDueTex = 0
        $maxDueAge = 0
        $droppedPsoMax = 0
        $droppedIndMax = 0
        $pressureCount = 0
        $noRoomCount = 0
        $nobodyCount = 0
        $curBusy = $null
        $denseWindows = 0
        $slowWindows = 0

        $ansiRx = [regex]"\x1b\[[0-9;]*m"
        $hostRx = [regex]"vesper_gpu::host:\s+(\d+\.\d+)\s+fps,\s+(\d+\.\d+)\s+ms/frame\s+.*?\),\s+(\d+(?:\.\d+)?)\s+draws/frame,\s+dropped\s+(\d+(?:\.\d+)?)\s+without a host pipeline\s+\((\d+)\s+being made\)\s+and\s+(\d+(?:\.\d+)?)\s+indirect"
        $splitRx = [regex]"preparing split per frame:\s+ask_once\s+([\d.]+)\s+ms,\s+front\s+([\d.]+)\s+ms,\s+deferred\s+([\d.]+)\s+ms,\s+prelude\s+([\d.]+)\s+ms,\s+flush\+snap\s+([\d.]+)\s+ms,\s+card_before\s+([\d.]+)\s+ms"
        $busyRx = [regex]"the card about\s+(\d+)%\s+busy"
        $queueRx = [regex]"textures picked by index, the queue:\s+\d+\s+slots,\s+(\d+)\s+of them due\s+\(the oldest written\s+(\d+)\s+frames ago\)"
        $thinRx = [regex]"list calls translated by threads of ours per frame.*?:\s+\d+\s+in\s+([\d.]+)\s+ms"
        $port6Rx = [regex]"spins for claims\s+(\d+)"
        $osRx = [regex]"os health:\s+phys_free\s+(\d+)\s+MB,\s+commit_avail\s+\d+\s+MB,\s+ws\s+(\d+)\s+MB,\s+private\s+(\d+)\s+MB,\s+page_faults\s+([\d.]+)/s"

        $sr = [System.IO.StreamReader]::new($logPath, [System.Text.Encoding]::UTF8)
        try {
            while (-not $sr.EndOfStream) {
                $rawLine = $sr.ReadLine()
                if (-not $rawLine) { continue }
                $line = $ansiRx.Replace($rawLine, "")

                if ($line.Contains("host memory pressure")) { $pressureCount++ }
                if ($line.Contains("no room for more; they wait")) { $noRoomCount++ }
                if ($line.Contains("filled with nobody telling")) { $nobodyCount++ }
                if (($line.Contains(" ERROR ") -or $line.Contains("device-removed data") -or $line.Contains("page fault at ") -or $line.Contains("breadcrumbs") -or $line.StartsWith("Vesper:")) -and $errors.Count -lt 15) {
                    $errors.Add((Protect-TelemetryText -Text $line -RootPath $RootDir -RunPath $RunDir))
                }

                $m = $splitRx.Match($line)
                if ($m.Success) {
                    $askOnce.Add([double]$m.Groups[1].Value)
                    $front.Add([double]$m.Groups[2].Value)
                    $deferred.Add([double]$m.Groups[3].Value)
                    $prelude.Add([double]$m.Groups[4].Value)
                    $cardBefore.Add([double]$m.Groups[6].Value)
                    continue
                }
                $m = $busyRx.Match($line)
                if ($m.Success) {
                    $curBusy = [double]$m.Groups[1].Value
                    continue
                }
                $m = $queueRx.Match($line)
                if ($m.Success) {
                    $d = [int]$m.Groups[1].Value
                    $age = [int]$m.Groups[2].Value
                    if ($d -gt $maxDueTex) { $maxDueTex = $d; $maxDueAge = $age }
                    elseif ($d -eq $maxDueTex -and $age -gt $maxDueAge) { $maxDueAge = $age }
                    continue
                }
                $m = $thinRx.Match($line)
                if ($m.Success) {
                    $thinMs.Add([double]$m.Groups[1].Value)
                    continue
                }
                $m = $port6Rx.Match($line)
                if ($m.Success) {
                    $spins.Add([int]$m.Groups[1].Value)
                    continue
                }
                $m = $osRx.Match($line)
                if ($m.Success) {
                    $physMin.Add([int]$m.Groups[1].Value)
                    $wsList.Add([int]$m.Groups[2].Value)
                    $privList.Add([int]$m.Groups[3].Value)
                    $pfList.Add([double]$m.Groups[4].Value)
                    continue
                }
                $m = $hostRx.Match($line)
                if ($m.Success) {
                    $fpsV = [double]$m.Groups[1].Value
                    $msV = [double]$m.Groups[2].Value
                    $drV = [double]$m.Groups[3].Value
                    $psoD = [int][double]$m.Groups[4].Value
                    $indD = [int][double]$m.Groups[6].Value
                    if ($psoD -gt $droppedPsoMax) { $droppedPsoMax = $psoD }
                    if ($indD -gt $droppedIndMax) { $droppedIndMax = $indD }
                    if ($drV -ge 200) {
                        $winFps.Add($fpsV)
                        $winMs.Add($msV)
                        if ($drV -ge 5000) { $denseWindows++ }
                        if ($msV -ge 150.0) { $slowWindows++ }
                        if ($null -ne $curBusy) {
                            $busyAll.Add($curBusy)
                            if ($msV -le 55.0) { $busyFast.Add($curBusy) }
                            elseif ($msV -ge 150.0) { $busySlow.Add($curBusy) }
                        }
                    }
                    $curBusy = $null
                }
            }
        } finally {
            $sr.Dispose()
        }

        $logStats = [ordered]@{
            present = $true
            gameplay_windows = $winMs.Count
            dense_windows_5k = $denseWindows
            slow_windows_150ms = $slowWindows
            window_fps_med = Get-Median -Values $winFps.ToArray()
            window_ms_med = Get-Median -Values $winMs.ToArray()
            gpu_busy_mean = Get-Mean -Values $busyAll.ToArray()
            gpu_busy_fast_med = Get-Median -Values $busyFast.ToArray()
            gpu_busy_slow_med = Get-Median -Values $busySlow.ToArray()
            prep_ask_once_med = Get-Median -Values $askOnce.ToArray()
            prep_front_med = Get-Median -Values $front.ToArray()
            prep_deferred_med = Get-Median -Values $deferred.ToArray()
            prep_prelude_med = Get-Median -Values $prelude.ToArray()
            prep_card_before_med = Get-Median -Values $cardBefore.ToArray()
            thin_ms_med = Get-Median -Values $thinMs.ToArray()
            claims_spins_max = if ($spins.Count -gt 0) { ($spins | Measure-Object -Maximum).Maximum } else { 0 }
            max_due_tex = $maxDueTex
            max_due_age_frames = $maxDueAge
            os_phys_free_min_mb = if ($physMin.Count -gt 0) { ($physMin | Measure-Object -Minimum).Minimum } else { $null }
            os_ws_peak_mb = if ($wsList.Count -gt 0) { ($wsList | Measure-Object -Maximum).Maximum } else { $null }
            os_priv_peak_mb = if ($privList.Count -gt 0) { ($privList | Measure-Object -Maximum).Maximum } else { $null }
            os_page_faults_med = Get-Median -Values $pfList.ToArray()
            dropped_pso_max = $droppedPsoMax
            dropped_ind_max = $droppedIndMax
            mem_pressure_events = $pressureCount
            no_room_events = $noRoomCount
            nobody_telling_events = $nobodyCount
            errors = @($errors)
        }
    }

    $summaryObj = [ordered]@{
        run_id = $runId
        profile = $resolvedProfile
        exit_code = $ExitCode
        meta = $meta
        csv = $csvStats
        telemetry = $logStats
    }
    $summaryObj | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $RunDir "summary.json") -Encoding UTF8

    $gitSha = if ($meta -and $meta.git -and $meta.git.sha) { $meta.git.sha } else { "unknown" }
    $gitBranch = if ($meta -and $meta.git -and $meta.git.branch) { $meta.git.branch } else { "unknown" }
    $gitDirty = if ($meta -and $meta.git -and $meta.git.dirty) { " (dirty)" } else { "" }
    $exeShort = if ($meta -and $meta.exe -and $meta.exe.sha256_short) { $meta.exe.sha256_short } else { "unknown" }

    $cpuStr = "unknown CPU"
    $ramStr = "unknown RAM"
    $gpuStr = "unknown GPU"
    $osStr = "unknown OS"
    if ($meta -and $meta.host) {
        if ($meta.host.cpu) {
            $cpuStr = "$($meta.host.cpu.name) ($($meta.host.cpu.cores)C/$($meta.host.cpu.threads)T)"
        }
        if ($meta.host.ram) {
            $mhzStr = if ($meta.host.ram.mhz -and $meta.host.ram.mhz.Count -gt 0) { " @ $($meta.host.ram.mhz -join '/') MHz" } else { "" }
            $ramStr = "$($meta.host.ram.total_gb) GB$mhzStr"
        }
        if ($meta.host.gpus) {
            $gpuStr = ($meta.host.gpus | ForEach-Object { "$($_.name) [$($_.driver)]" }) -join "; "
        }
        if ($meta.host.os) {
            $osStr = "$($meta.host.os.caption) (build $($meta.host.os.build))"
        }
    }

    $durFramesVal = if ($csvStats.present) {
        "$($csvStats.duration_s) s / $($csvStats.gameplay_frames) gameplay ($($csvStats.total_frames) total)"
    } else {
        "N/A (no frame CSV)"
    }
    $p50Val = if ($csvStats.present) {
        "$($csvStats.p50_fps) FPS ($($csvStats.p50_ms) ms)"
    } else {
        "N/A"
    }
    $p95Val = if ($csvStats.present) {
        "$($csvStats.p95_ms) ms"
    } else {
        "N/A"
    }
    $p99Val = if ($csvStats.present) {
        "$($csvStats.p99_ms) ms / $($csvStats.low_1pct_fps) FPS"
    } else {
        "N/A"
    }
    $gt100Val = if ($csvStats.present) {
        "$($csvStats.pct_gt_100ms)% ($($csvStats.count_gt_100ms) frames)"
    } else {
        "N/A"
    }
    $streakVal = if ($csvStats.present) {
        if ($csvStats.longest_streak_frames -gt 0) {
            "$($csvStats.longest_streak_frames) frames ($($csvStats.longest_streak_ms) ms @ $($csvStats.longest_streak_start_s) s)"
        } else {
            "0 frames (0 ms)"
        }
    } else {
        "N/A"
    }
    $gpuBusyVal = if ($logStats.present) {
        "$($logStats.gpu_busy_fast_med)% / $($logStats.gpu_busy_slow_med)% (mean $($logStats.gpu_busy_mean)%)"
    } else {
        "N/A"
    }
    $ramFreeMin = if ($csvStats.present -and $null -ne $csvStats.phys_free_min_mb) {
        "$($csvStats.phys_free_min_mb) MB"
    } elseif ($logStats.present -and $null -ne $logStats.os_phys_free_min_mb) {
        "$($logStats.os_phys_free_min_mb) MB"
    } else {
        "N/A"
    }
    $privPeak = if ($logStats.present -and $null -ne $logStats.os_priv_peak_mb) {
        "$($logStats.os_priv_peak_mb) MB"
    } else {
        "N/A"
    }
    $ramVal = "$ramFreeMin free min / $privPeak private peak"
    $anomVal = if ($logStats.present) {
        "pressure=$($logStats.mem_pressure_events), no_room=$($logStats.no_room_events), dropped_pso=$($logStats.dropped_pso_max), dropped_ind=$($logStats.dropped_ind_max)"
    } else {
        "N/A"
    }

    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine("### Vesper Telemetry Report -- ``$resolvedProfile``")
    [void]$sb.AppendLine("- **Run:** ``$runId`` | **Exit Code:** ``$ExitCode`` | **Output:** ``$(if ($meta -and $meta.output) { $meta.output } else { 'unknown' })`` | **HW BVH:** ``$(if ($meta -and $meta.hw_bvh) { $meta.hw_bvh } else { 'unknown' })``")
    [void]$sb.AppendLine("- **Build:** ``vesper`` ``$gitSha`` (``$gitBranch``$gitDirty) | exe ``$exeShort``")
    [void]$sb.AppendLine("- **System:** $gpuStr | $cpuStr | $ramStr | $osStr")
    [void]$sb.AppendLine("")
    [void]$sb.AppendLine("| Metric | Value |")
    [void]$sb.AppendLine("| --- | --- |")
    [void]$sb.AppendLine("| Duration / Frames | $durFramesVal |")
    [void]$sb.AppendLine("| p50 Median FPS (ms) | $p50Val |")
    [void]$sb.AppendLine("| p95 Frame Time | $p95Val |")
    [void]$sb.AppendLine("| p99 Frame Time / 1% Low | $p99Val |")
    [void]$sb.AppendLine("| Frames > 100 ms % | $gt100Val |")
    [void]$sb.AppendLine("| Longest > 100 ms Streak | $streakVal |")
    [void]$sb.AppendLine("| GPU Busy (fast / slow) | $gpuBusyVal |")
    [void]$sb.AppendLine("| RAM Free Min / Private Peak | $ramVal |")
    [void]$sb.AppendLine("| Anomalies (pressure / no_room / dropped) | $anomVal |")
    if ($logStats.present -and $logStats.errors.Count -gt 0) {
        [void]$sb.AppendLine("")
        [void]$sb.AppendLine("<details><summary>Errors / Crash Data ($($logStats.errors.Count) lines)</summary>")
        [void]$sb.AppendLine("")
        [void]$sb.AppendLine('```text')
        foreach ($e in $logStats.errors) {
            [void]$sb.AppendLine($e)
        }
        [void]$sb.AppendLine('```')
        [void]$sb.AppendLine("</details>")
    }
    [void]$sb.AppendLine("")
    [void]$sb.AppendLine("Visual Notes: <clean / any texture, lighting, or crash notes>")

    $summaryText = Protect-TelemetryText -Text $sb.ToString() -RootPath $RootDir -RunPath $RunDir
    $summaryText | Set-Content (Join-Path $RunDir "summary.txt") -Encoding UTF8
    Write-Host ""
    Write-Host $summaryText

    $telemetryRoot = Split-Path (Split-Path $RunDir -Parent) -Parent
    $zipPath = Join-Path $telemetryRoot "vesper_report_$runId.zip"
    $candidateNames = @("meta.json", "env.txt", "summary.txt", "summary.json", "drive_frames.csv", "drive_telemetry.log")
    $toZip = New-Object System.Collections.Generic.List[string]
    foreach ($name in $candidateNames) {
        $p = Join-Path $RunDir $name
        if (Test-Path $p) {
            $len = (Get-Item $p).Length
            if ($len -le 100MB) {
                $toZip.Add($p)
            }
        }
    }
    if ($toZip.Count -gt 0) {
        if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
        Compress-Archive -Path $toZip.ToArray() -DestinationPath $zipPath -CompressionLevel Optimal -Force
        $zipMb = [math]::Round(((Get-Item $zipPath).Length / 1MB), 2)
        Write-Host "READY TO SEND: $zipPath ($zipMb MB)" -ForegroundColor Green
        Write-Host "Paste summary.txt + attach the zip above to the pinned Telemetry issue: https://github.com/monte-alt/vesper/issues" -ForegroundColor Cyan
        if ($env:NO_EXPLORER -ne "1" -and (Test-Path $zipPath)) {
            try { Start-Process explorer.exe -ArgumentList "/select,`"$zipPath`"" } catch {}
        }
    }
    exit 0
}
