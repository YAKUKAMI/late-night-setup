# Streams the current Windows media session as JSON lines on stdout.
# Accepts "toggle", "next", "prev" and "wallpaper <window handle> <x> <y> <width> <height>" (0 to stop)
# and "behind-icons <window handle> <x> <y> <width> <height>" on stdin; exits when stdin closes.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
Add-Type -AssemblyName System.Runtime.WindowsRuntime

$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType = WindowsRuntime]

$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1

Add-Type -Namespace Native -Name Window -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr SetParent(IntPtr window, IntPtr parent);
[DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
[DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
[DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint relation);
[DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] public static extern IntPtr SetWindowLongPtr(IntPtr window, int index, IntPtr value);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int w, int h, uint flags);
'@

function Test-Area([IntPtr]$window, [int[]]$area) {
    $rect = New-Object Native.Window+Rect
    $null = [Native.Window]::GetWindowRect($window, [ref]$rect)
    $rect.Left -eq $area[0] -and $rect.Top -eq $area[1] -and
    ($rect.Right - $rect.Left) -eq $area[2] -and ($rect.Bottom - $rect.Top) -eq $area[3]
}

# Keeps a window directly above the desktop, below every app. Win+D reorders windows, so this runs on
# every pass. Being owned by the desktop keeps the window visible while the desktop is raised.
function Set-OnWallpaper([IntPtr]$window, [int[]]$area) {
    $ownerIndex = -8
    $previous = 3
    $owner = 4
    # The second flag stops Chromium from shrinking the window to leave room for docks and taskbars.
    $flags = 0x10 -bor 0x400
    $desktop = [Native.Window]::GetShellWindow()
    if ([Native.Window]::GetWindow($window, $owner) -ne $desktop) {
        $null = [Native.Window]::SetWindowLongPtr($window, $ownerIndex, $desktop)
    }
    $above = [Native.Window]::GetWindow($desktop, $previous)
    if ($above -ne $window) {
        $null = [Native.Window]::SetWindowPos($window, $above, $area[0], $area[1], $area[2], $area[3], $flags)
    } elseif (-not (Test-Area $window $area)) {
        $noOrder = 0x4
        $null = [Native.Window]::SetWindowPos($window, [IntPtr]::Zero, $area[0], $area[1], $area[2], $area[3], $flags -bor $noOrder)
    }
}

# Puts a window inside the desktop, between the icons and the wallpaper.
function Set-BehindIcons([IntPtr]$window, [int[]]$area) {
    $style = -16
    $previous = 3
    $noActivate = 0x10
    $desktop = [Native.Window]::GetShellWindow()
    $icons = [Native.Window]::FindWindowEx($desktop, [IntPtr]::Zero, 'SHELLDLL_DefView', $null)
    if ($icons -eq [IntPtr]::Zero) {
        # Other desktop layouts keep the icons elsewhere. Stay at the bottom, so the window never covers an app.
        $bottom = [IntPtr]1
        $noMoveOrSize = 0x3
        $null = [Native.Window]::SetWindowPos($window, $bottom, 0, 0, 0, 0, $noActivate -bor $noMoveOrSize)
        return
    }
    if ([Native.Window]::GetParent($window) -ne $desktop) {
        $child = ([Native.Window]::GetWindowLongPtr($window, $style).ToInt64() -band 0x7FFFFFFF) -bor 0x40000000
        $null = [Native.Window]::SetWindowLongPtr($window, $style, [IntPtr]$child)
        $null = [Native.Window]::SetParent($window, $desktop)
    } elseif ([Native.Window]::GetWindow($window, $previous) -eq $icons -and (Test-Area $window $area)) { return }
    # Child positions count from the corner of the whole desktop, which is not 0,0 with a screen on the left.
    $rect = New-Object Native.Window+Rect
    $null = [Native.Window]::GetWindowRect($desktop, [ref]$rect)
    $null = [Native.Window]::SetWindowPos($window, $icons, ($area[0] - $rect.Left), ($area[1] - $rect.Top), $area[2], $area[3], $noActivate)
}

function Wait-WinRt($operation, [type]$resultType) {
    $task = $asTask.MakeGenericMethod($resultType).Invoke($null, @($operation))
    if (-not $task.Wait(3000)) { throw 'WinRT call timed out' }
    $task.Result
}

# PowerShell cannot cast the COM stream to IInputStream itself; reflection can.
$asStream = [System.IO.WindowsRuntimeStreamExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsStreamForRead' -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IInputStream'
} | Select-Object -First 1

function Read-Thumbnail($reference) {
    if ($null -eq $reference) { return $null }
    $source = Wait-WinRt ($reference.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType])
    $stream = $asStream.Invoke($null, @($source))
    $memory = New-Object System.IO.MemoryStream
    try {
        $stream.CopyTo($memory)
        if ($memory.Length -eq 0) { return $null }
        "data:$($source.ContentType);base64,$([Convert]::ToBase64String($memory.ToArray()))"
    } finally { $stream.Dispose(); $memory.Dispose() }
}

function Select-Session($manager) {
    $sessions = @($manager.GetSessions())
    $spotify = $sessions | Where-Object { $_.SourceAppUserModelId -match 'spotify' } | Select-Object -First 1
    if ($spotify) { return $spotify }
    $manager.GetCurrentSession()
}

$managerType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]
$propertiesType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties]
$manager = Wait-WinRt ($managerType::RequestAsync()) $managerType

$stdin = New-Object System.IO.StreamReader ([Console]::OpenStandardInput())
$pending = $stdin.ReadLineAsync()
$wallpaperWindow = [IntPtr]::Zero
$backdropWindow = [IntPtr]::Zero
$lastKey = $null
$lastArt = $null

while ($true) {
    try {
        $session = Select-Session $manager
        while ($pending.IsCompleted) {
            $command = $pending.Result
            if ($null -eq $command) { exit 0 }
            if ($command -match '^wallpaper (\d+) (-?\d+) (-?\d+) (\d+) (\d+)$') {
                $wallpaperWindow = [IntPtr][long]$Matches[1]
                $area = [int[]]($Matches[2], $Matches[3], $Matches[4], $Matches[5])
            } elseif ($command -match '^behind-icons (\d+) (-?\d+) (-?\d+) (\d+) (\d+)$') {
                $backdropWindow = [IntPtr][long]$Matches[1]
                $area = [int[]]($Matches[2], $Matches[3], $Matches[4], $Matches[5])
            } elseif ($session) {
                switch ($command) {
                    'toggle' { $null = Wait-WinRt ($session.TryTogglePlayPauseAsync()) ([bool]) }
                    'next' { $null = Wait-WinRt ($session.TrySkipNextAsync()) ([bool]) }
                    'prev' { $null = Wait-WinRt ($session.TrySkipPreviousAsync()) ([bool]) }
                }
            }
            $pending = $stdin.ReadLineAsync()
        }
        if ($wallpaperWindow -ne [IntPtr]::Zero) { Set-OnWallpaper $wallpaperWindow $area }
        if ($backdropWindow -ne [IntPtr]::Zero) { Set-BehindIcons $backdropWindow $area }

        if (-not $session) {
            $lastKey = $null; $lastArt = $null
            [Console]::WriteLine('{"active":false}')
        } else {
            $properties = Wait-WinRt ($session.TryGetMediaPropertiesAsync()) $propertiesType
            $timeline = $session.GetTimelineProperties()
            $playing = "$($session.GetPlaybackInfo().PlaybackStatus)" -eq 'Playing'
            $position = $timeline.Position.TotalSeconds
            # Apps report the position only now and then, so advance it by its age.
            if ($playing -and $timeline.LastUpdatedTime.Year -gt 2000) {
                $position += ([DateTimeOffset]::Now - $timeline.LastUpdatedTime).TotalSeconds
            }
            $duration = $timeline.EndTime.TotalSeconds
            if ($duration -gt 0) { $position = [Math]::Min($position, $duration) }
            $state = [ordered]@{
                active = $true; title = $properties.Title; artist = $properties.Artist
                album = $properties.AlbumTitle; playing = $playing
                position = [Math]::Max(0.0, $position); duration = $duration
            }
            # The cover can arrive a moment after the title, so keep checking it for changes.
            $key = "$($properties.Artist)|$($properties.Title)"
            if ($key -ne $lastKey) { $lastKey = $key; $lastArt = $null; $artChecks = 0 }
            if ($artChecks -lt 12) {
                $artChecks++
                $art = $null
                try { $art = Read-Thumbnail $properties.Thumbnail } catch { [Console]::Error.WriteLine("thumbnail: $_") }
                if ($art -and $art -ne $lastArt) { $lastArt = $art; $state.art = $art }
            }
            [Console]::WriteLine(($state | ConvertTo-Json -Compress))
        }
    } catch {
        [Console]::Error.WriteLine("$_")
        try { $manager = Wait-WinRt ($managerType::RequestAsync()) $managerType } catch { }
    }
    Start-Sleep -Milliseconds 300
}
