param(
    [ValidateRange(1, 65535)][int]$Port = 47470,
    [ValidateRange(16, 3840)][int]$Width = 1920,
    [ValidateRange(16, 2160)][int]$Height = 1080,
    [ValidateRange(1, 60)][int]$Fps = 30,
    [ValidateSet(0, 90, 180, 270)][int]$OutputRotation = 0,
    [ValidateRange(0, 3600)][int]$DisconnectAfterSeconds = 0
)

$ErrorActionPreference = 'Stop'
if (($Width % 2) -or ($Height % 2)) { throw 'H.264 baseline requires even dimensions.' }
$ffmpegPath = (Get-Command ffmpeg -CommandType Application).Source
# Stop the encoder itself when a Scoop launcher was resolved on PATH.
$shim = [IO.Path]::ChangeExtension($ffmpegPath, '.shim')
if (Test-Path -LiteralPath $shim -PathType Leaf) {
    $target = Get-Content -LiteralPath $shim | Select-String '^\s*path\s*=\s*"([^"]+)"\s*$' | Select-Object -First 1
    if ($target -and (Test-Path -LiteralPath $target.Matches[0].Groups[1].Value -PathType Leaf)) {
        $ffmpegPath = $target.Matches[0].Groups[1].Value
    }
}
$binary = [Text.Encoding]::GetEncoding(28591)
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$clock = [Diagnostics.Stopwatch]::StartNew()
$aud = $binary.GetString([byte[]]@(0, 0, 0, 1, 9))
$nalStart = [regex]::new('\x00\x00(?:\x00)?\x01(?<header>[\s\S])', 'Compiled')
$maxPayload = 4MB

function Get-Timestamp {
    [uint32]($clock.ElapsedMilliseconds -band 4294967295L)
}

function Write-Frame([IO.Stream]$Stream, [byte]$Type, [uint32]$Timestamp, [byte[]]$Payload) {
    if ($Payload.Length -gt $maxPayload) { throw 'Frame exceeds the 4 MiB payload limit.' }
    $header = [byte[]]::new(9)
    $header[0] = $Type
    $sizeBytes = [BitConverter]::GetBytes([uint32]$Payload.Length)
    $timeBytes = [BitConverter]::GetBytes($Timestamp)
    if ([BitConverter]::IsLittleEndian) {
        [Array]::Reverse($sizeBytes)
        [Array]::Reverse($timeBytes)
    }
    [Array]::Copy($sizeBytes, 0, $header, 1, 4)
    [Array]::Copy($timeBytes, 0, $header, 5, 4)
    $Stream.Write($header, 0, 9)
    if ($Payload.Length) { $Stream.Write($Payload, 0, $Payload.Length) }
}

function Read-UInt32([byte[]]$Bytes, [int]$Offset) {
    $value = [byte[]]::new(4)
    [Array]::Copy($Bytes, $Offset, $value, 0, 4)
    if ([BitConverter]::IsLittleEndian) { [Array]::Reverse($value) }
    [BitConverter]::ToUInt32($value, 0)
}

function Write-Control([IO.Stream]$Stream, [hashtable]$Message) {
    $json = ConvertTo-Json -InputObject $Message -Compress -Depth 5
    Write-Frame $Stream 4 (Get-Timestamp) ($utf8.GetBytes($json))
}

function Write-Capabilities([IO.Stream]$Stream, [hashtable]$Settings) {
    Write-Control $Stream @{
        op = 'capabilities'
        cameras = @(
            @{ id = '0'; facing = 'back'; label = 'Back wide'; max_zoom = 8.0; has_torch = $true }
            @{ id = '1'; facing = 'front'; label = 'Front'; max_zoom = 4.0; has_torch = $false }
        )
        active_camera_id = $Settings.camera
        width = $Settings.width
        height = $Settings.height
        fps = $Settings.fps
        bitrate_kbps = $Settings.bitrate
        battery_pct = 255
        output_rotation = $OutputRotation
    }
}

function Start-Encoder([hashtable]$Settings) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $ffmpegPath
    $lens = if ($Settings.camera -eq '1') { '-vf hflip ' } else { '' }
    $start.Arguments = "-hide_banner -loglevel error -nostdin -re -f lavfi -i testsrc2=size=$($Settings.width)x$($Settings.height):rate=$($Settings.fps) $($lens)-c:v libx264 -profile:v baseline -tune zerolatency -g $($Settings.fps) -b:v $($Settings.bitrate)k -x264-params aud=1:repeat-headers=1 -flush_packets 1 -f h264 pipe:1"
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.CreateNoWindow = $true
    [Diagnostics.Process]::Start($start)
}

function Stop-Encoder([Diagnostics.Process]$Encoder) {
    if ($null -eq $Encoder) { return }
    try {
        if (!$Encoder.HasExited) { $Encoder.Kill() }
        $Encoder.WaitForExit()
    } finally {
        $Encoder.Dispose()
    }
}

function Write-AccessUnit([IO.Stream]$Stream, [string]$Unit, [hashtable]$Video) {
    $starts = $nalStart.Matches($Unit)
    $config = [Text.StringBuilder]::new()
    $picture = [Text.StringBuilder]::new()
    $type = 0
    for ($i = 0; $i -lt $starts.Count; $i++) {
        $from = $starts[$i].Index
        $until = if ($i + 1 -lt $starts.Count) { $starts[$i + 1].Index } else { $Unit.Length }
        $kind = [int][char]$starts[$i].Groups['header'].Value[0] -band 31
        if ($kind -eq 7 -or $kind -eq 8) {
            $null = $config.Append($Unit, $from, $until - $from)
        } else {
            $null = $picture.Append($Unit, $from, $until - $from)
            if ($kind -eq 5) { $type = 2 }
            if ($kind -ge 1 -and $kind -le 4 -and !$type) { $type = 3 }
        }
    }
    if ($null -eq $Video.timestamp) { $Video.timestamp = Get-Timestamp }
    $elapsed = [uint64][Math]::Floor($Video.frames * 1000.0 / $Video.fps)
    $timestamp = [uint32](([uint64]$Video.timestamp + $elapsed) -band 4294967295L)
    if ($config.Length) { Write-Frame $Stream 1 $timestamp ($binary.GetBytes($config.ToString())) }
    if ($type) {
        Write-Frame $Stream $type $timestamp ($binary.GetBytes($picture.ToString()))
        $Video.streaming = $true
        $Video.frames += 1
    }
}

function Receive-Control([IO.Stream]$Stream, [string]$Incoming, [hashtable]$Settings, [hashtable]$Video) {
    while ($Incoming.Length -ge 9) {
        $header = $binary.GetBytes($Incoming.Substring(0, 9))
        $length = Read-UInt32 $header 1
        if ($length -gt $maxPayload) { throw 'Control exceeds the 4 MiB payload limit.' }
        if ($Incoming.Length -lt (9 + $length)) { break }
        $payload = $binary.GetBytes($Incoming.Substring(9, $length))
        $Incoming = $Incoming.Substring(9 + $length)
        if ($header[0] -eq 5) {
            Write-Frame $Stream 5 (Read-UInt32 $header 5) $payload
            continue
        }
        if ($header[0] -ne 4) { continue }

        $message = $null
        $ok = $true
        try {
            $control = ConvertFrom-Json -InputObject ($utf8.GetString($payload))
            switch ($control.op) {
                'get_capabilities' { Write-Capabilities $Stream $Settings }
                'set_camera' {
                    if ($control.camera_id -notin @('0', '1')) { throw 'Unknown camera.' }
                    if ($control.camera_id -ne $Settings.camera) {
                        $Settings.camera = [string]$control.camera_id
                        $Settings.controls = @{}
                        $Video.restart = $true
                    }
                    Write-Capabilities $Stream $Settings
                    $message = 'Camera selected.'
                }
                'set_format' {
                    $w = [int]$control.width
                    $h = [int]$control.height
                    $rate = [int]$control.fps
                    $bitrate = [int]$control.bitrate_kbps
                    if ($w -lt 16 -or $w -gt 3840 -or $w % 2 -or $h -lt 16 -or $h -gt 2160 -or $h % 2 -or
                        $rate -lt 1 -or $rate -gt 60 -or $bitrate -lt 2000 -or $bitrate -gt 12000) {
                        throw 'Unsupported format.'
                    }
                    if ($Settings.width -ne $w -or $Settings.height -ne $h -or $Settings.fps -ne $rate -or $Settings.bitrate -ne $bitrate) {
                        $Settings.width = $w
                        $Settings.height = $h
                        $Settings.fps = $rate
                        $Settings.bitrate = $bitrate
                        $Video.restart = $true
                    }
                    Write-Capabilities $Stream $Settings
                    $message = 'Format applied.'
                }
                'set_control' {
                    if ($control.torch -and $Settings.camera -eq '1') { throw 'The front camera has no torch.' }
                    foreach ($name in @('af_lock', 'ae_lock', 'ev_comp', 'zoom', 'torch')) {
                        if ($null -ne $control.$name) { $Settings.controls[$name] = $control.$name }
                    }
                    $message = 'Controls applied.'
                }
                'request_keyframe' {
                    if ($Video.streaming) { $Video.restart = $true }
                    $message = 'Keyframe requested.'
                }
                'set_blackout' {
                    $Settings.blackout = [bool]$control.enabled
                    $message = 'Blackout updated.'
                }
                default { throw 'Unknown control.' }
            }
        } catch {
            $ok = $false
            $message = $_.Exception.Message
        }
        if ($null -ne $message) { Write-Control $Stream @{ op = 'status'; ok = $ok; message = $message } }
    }
    $Incoming
}

function Invoke-Client([Net.Sockets.TcpClient]$Client, [int]$DisconnectAfter) {
    $connectedFor = [Diagnostics.Stopwatch]::StartNew()
    $Client.NoDelay = $true
    $Client.SendTimeout = 1000
    $stream = $Client.GetStream()
    $settings = @{ width = $Width; height = $Height; fps = $Fps; bitrate = 4000; camera = '0'; controls = @{}; blackout = $false }
    $video = @{ streaming = $false; restart = $true }
    $controlBuffer = [byte[]]::new(8192)
    $videoBuffer = [byte[]]::new(65536)
    $incoming = ''
    $encoded = ''
    $encoder = $null
    $read = $null
    try {
        Write-Capabilities $stream $settings
        while ($true) {
            if ($DisconnectAfter -gt 0 -and $connectedFor.Elapsed.TotalSeconds -ge $DisconnectAfter) { break }
            if ($stream.DataAvailable) {
                $bytes = $stream.Read($controlBuffer, 0, $controlBuffer.Length)
                if (!$bytes) { break }
                $incoming += $binary.GetString($controlBuffer, 0, $bytes)
                $incoming = Receive-Control $stream $incoming $settings $video
            } elseif ($Client.Client.Poll(0, [Net.Sockets.SelectMode]::SelectRead)) {
                if ($Client.Available -eq 0) { break }
            }

            if ($video.restart) {
                Stop-Encoder $encoder
                $encoder = $null
                $encoder = Start-Encoder $settings
                $stdout = $encoder.StandardOutput.BaseStream
                $encoded = ''
                $read = $stdout.ReadAsync($videoBuffer, 0, $videoBuffer.Length)
                $video.streaming = $false
                $video.restart = $false
                $video.timestamp = $null
                $video.frames = 0
                $video.fps = $settings.fps
            }
            if ($read.IsCompleted) {
                $bytes = $read.GetAwaiter().GetResult()
                if (!$bytes) { throw 'FFmpeg closed its video output.' }
                $encoded += $binary.GetString($videoBuffer, 0, $bytes)
                $read = $stdout.ReadAsync($videoBuffer, 0, $videoBuffer.Length)
                $first = $encoded.IndexOf($aud, [StringComparison]::Ordinal)
                if ($first -gt 0) { $encoded = $encoded.Substring($first) }
                if ($first -ge 0) {
                    $next = $encoded.IndexOf($aud, $aud.Length, [StringComparison]::Ordinal)
                    while ($next -ge 0) {
                        Write-AccessUnit $stream ($encoded.Substring(0, $next)) $video
                        $encoded = $encoded.Substring($next)
                        $next = $encoded.IndexOf($aud, $aud.Length, [StringComparison]::Ordinal)
                    }
                }
                if ($encoded.Length -gt $maxPayload) { throw 'No complete access unit within 4 MiB.' }
            } else {
                Start-Sleep -Milliseconds 3
            }
        }
    } finally {
        Stop-Encoder $encoder
        $Client.Dispose()
    }
}

$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $Port)
$listener.Start()
try {
    Write-Host "FeatherCam mock sender listening on 127.0.0.1:$Port ($($Width)x$Height at $Fps fps)"
    while ($true) {
        if (!$listener.Pending()) {
            Start-Sleep -Milliseconds 40
            continue
        }
        $client = $listener.AcceptTcpClient()
        try {
            $disconnect = $DisconnectAfterSeconds
            $DisconnectAfterSeconds = 0
            Invoke-Client $client $disconnect
        } catch {
            Write-Warning "Client ended: $($_.Exception.Message)"
            $client.Dispose()
        }
    }
} finally {
    $listener.Stop()
}
