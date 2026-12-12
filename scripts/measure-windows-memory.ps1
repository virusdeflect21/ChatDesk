# Reproducible Windows benchmark; no real website or chat data is loaded.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [ValidateSet('Balanced','Sleep')][string]$Memory='Balanced',
    [switch]$Hidden,
    [ValidateRange(1,600)][int]$TeardownSeconds=30,
    [ValidateRange(1,900)][int[]]$SampleAtSeconds=@(5,15,35,45),
    [switch]$ExerciseWake
)
$ErrorActionPreference='Stop'
if ($null -eq ('ChatDeskBenchmarkWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class ChatDeskBenchmarkWindow {
    private delegate bool Callback(IntPtr h, IntPtr unused);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Callback callback, IntPtr lParam);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(IntPtr h, StringBuilder text, int len);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] private static extern bool PostMessage(IntPtr h, uint Msg, IntPtr wParam, IntPtr lParam);
    public static IntPtr Find(int processId) {
        IntPtr result = IntPtr.Zero;
        EnumWindows(delegate(IntPtr hwnd, IntPtr unused) {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner != processId) return true;
            var caption = new StringBuilder(200);
            GetWindowText(hwnd, caption, caption.Capacity);
            if (!caption.ToString().EndsWith("Google Chat", StringComparison.Ordinal)) return true;
            result = hwnd;
            return false;
        }, IntPtr.Zero);
        return result;
    }
    public static bool Close(IntPtr h) {
        return h != IntPtr.Zero && PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero);
    }
}
'@
}
$exePath=(Resolve-Path -LiteralPath $Exe).ProviderPath
if ([IO.Path]::GetExtension($exePath) -ne '.exe') { throw 'Choose a ChatDesk executable.' }
if (@([Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners() |
    Where-Object Port -eq 39147).Count) { throw 'Quit ChatDesk before testing: its single-instance port is in use.' }
$key=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run',$false)
if ($key) {
    try {
        if ($key.GetValueNames() -contains 'ChatDesk') { throw 'Disable ChatDesk Start at login before benchmarking.' }
    } finally { $key.Dispose() }
}
if (@(Get-ChildItem Env:WEBVIEW2_*).Count) { throw 'Clear inherited WEBVIEW2_* overrides in your test shell first.' }
# The desktop shell registers its notification identity independently of its data
# folder. Preserve only the two values that it can alter, including value kinds.
$identityParent='Software\Classes\AppUserModelId'
$identityLeaf='ChatDesk.ChatDeskWeb'
$identityPath=Join-Path $identityParent $identityLeaf
$original=@{}
$identityKey=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($identityPath,$false)
$identityExisted=$null -ne $identityKey
if ($identityKey) {
    try {
        foreach ($name in @('DisplayName','IconUri')) {
            if ($identityKey.GetValueNames() -contains $name) {
                $original[$name]=@($identityKey.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames),$identityKey.GetValueKind($name))
            }
        }
    } finally { $identityKey.Dispose() }
}
$root=Join-Path ([IO.Path]::GetTempPath()) ('chatdesk-mem-'+[Guid]::NewGuid().ToString('N'))
$app=Join-Path $root ChatDeskWeb
$profile=Join-Path $app profile
$loaded=Join-Path $root loaded.txt
$main=$null
$caught=@{}
function Get-MatchedProcesses([int]$mainId,[string]$profilePath) {
    $all=@(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,CommandLine -Filter "Name='msedgewebview2.exe'")
    $ids=@{$mainId=$true}
    $exact=[regex]::Escape($profilePath)
    $profileArg='(?i)(?:^|\s)--user-data-dir=(?:"'+$exact+'"|'+$exact+')(?=\s|$)'
    do {
        $added=$false
        foreach ($p in $all) {
            $id=[int]$p.ProcessId
            if (!$ids.ContainsKey($id) -and ($ids.ContainsKey([int]$p.ParentProcessId) -or $p.CommandLine -match $profileArg)) {
                $ids[$id]=$true
                $added=$true
            }
        }
    } while ($added)
    Get-Process -Id @($ids.Keys) -ErrorAction SilentlyContinue
}
$vars=@{
    LOCALAPPDATA=$root
    WEBVIEW2_USER_DATA_FOLDER=$profile
    CHATDESK_WEB_URL='about:blank'
    CHATDESK_WEB_LOADED_MARKER=$loaded
    CHATDESK_WEB_DEEP_SLEEP=$null
    CHATDESK_WEB_TEARDOWN_SECS="$TeardownSeconds"
    CHATDESK_WEB_WINDOW_MARKER=$null
    CHATDESK_WEB_NOTIFY_MARKER=$null
    CHATDESK_WEB_BADGE_MARKER=$null
    CHATDESK_WEB_TEST_NOTIFY=$null
    CHATDESK_WEB_SOFTWARE_RENDERING=$null
}
$prior=@{}
$woke=$false
$closed=$false
if ($ExerciseWake -and (!$Hidden -or $Memory -ne 'Sleep' -or $SampleAtSeconds.Count -lt 3)) {
    throw 'Wake testing requires -Hidden -Memory Sleep with at least three distinct sample times.'
}
try {
    [void][IO.Directory]::CreateDirectory($app)
    Set-Content -LiteralPath (Join-Path $app 'settings.txt') -Encoding ASCII -Value @(
        'launch_at_login=0', ("start_hidden="+[int]$Hidden.IsPresent),
        ('preferences={"memory":"'+$Memory.ToLowerInvariant()+'","cli":false,"theme":"google","compact":true}')
    )
    try {
        foreach ($name in $vars.Keys) {
            $prior[$name]=[Environment]::GetEnvironmentVariable($name,'Process')
            if ($null -eq $vars[$name]) { Remove-Item -LiteralPath ("Env:"+$name) -ErrorAction SilentlyContinue }
            else { [Environment]::SetEnvironmentVariable($name,$vars[$name],'Process') }
        }
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $testExe=Join-Path $root 'ChatDesk-Bench.exe'
        Copy-Item -LiteralPath $exePath -Destination $testExe
        if ($Hidden) { $main=Start-Process -FilePath $testExe -WindowStyle Hidden -PassThru }
        else { $main=Start-Process -FilePath $testExe -PassThru }
    } finally {
        foreach ($name in $prior.Keys) {
            if ($null -eq $prior[$name]) { Remove-Item -LiteralPath ("Env:"+$name) -ErrorAction SilentlyContinue }
            else { [Environment]::SetEnvironmentVariable($name,$prior[$name],'Process') }
        }
    }
    foreach ($t in ($SampleAtSeconds | Sort-Object -Unique)) {
        while ($clock.Elapsed.TotalSeconds -lt $t) { Start-Sleep -Milliseconds 100 }
        $main.Refresh()
        if ($main.HasExited) { throw "Test app exited before the $t-second sample (exit $($main.ExitCode))." }
        $chatWindow=[ChatDeskBenchmarkWindow]::Find($main.Id)
        $processes=@(Get-MatchedProcesses $main.Id $profile)
        foreach ($p in $processes) { $caught[$p.Id]=$p }
        [pscustomobject]@{
            Exe=[IO.Path]::GetFileName($exePath)
            Scenario=$(if ($Hidden) { "Hidden+$Memory" } else { "Visible+$Memory" })
            SampleAtSeconds=$t
            ElapsedSeconds=[math]::Round($clock.Elapsed.TotalSeconds,2)
            Loaded=(Test-Path -LiteralPath $loaded)
            ChatWindowFound=($chatWindow -ne [IntPtr]::Zero)
            ChatWindowVisible=[ChatDeskBenchmarkWindow]::IsWindowVisible($chatWindow)
            WebView2Processes=@($processes | Where-Object ProcessName -eq 'msedgewebview2').Count
            PrivateMiB=[math]::Round(($processes | Measure-Object PrivateMemorySize64 -Sum).Sum/1MB,2)
            WorkingSetMiB=[math]::Round(($processes | Measure-Object WorkingSet64 -Sum).Sum/1MB,2)
            Fixture='about:blank (no Google session)'
        }
        if ($ExerciseWake -and !$woke) {
            # A second launch should poke the test process's singleton and exit before profile access.
            $testVars=[Diagnostics.ProcessStartInfo]::new($testExe)
            $testVars.UseShellExecute=$false
            $testVars.CreateNoWindow=$true
            foreach ($name in $vars.Keys) {
                if ($null -eq $vars[$name]) { $testVars.EnvironmentVariables.Remove($name) }
                else { $testVars.EnvironmentVariables[$name]=$vars[$name] }
            }
            $poke=[Diagnostics.Process]::Start($testVars)
            try {
                if (!$poke.WaitForExit(3000)) {
                    $poke.Kill()
                    throw 'The second isolated launch did not hand off to the benchmark instance.'
                }
                if ($poke.ExitCode -ne 0) { throw "Second isolated launch exited $($poke.ExitCode)." }
            } finally { $poke.Dispose() }
            $woke=$true
        } elseif ($ExerciseWake -and !$closed) {
            if (![ChatDeskBenchmarkWindow]::IsWindowVisible($chatWindow) -or ![ChatDeskBenchmarkWindow]::Close($chatWindow)) { throw 'The benchmark app did not expose a window after the second launch.' }
            $closed=$true
        }
    }
} finally {
    if ($main -and !$main.HasExited) {
        $main.Kill()
        [void]$main.WaitForExit(3000)
    }
    foreach ($p in $caught.Values) {
        try { if (!$p.HasExited) { $p.Kill(); [void]$p.WaitForExit(1000) } }
        catch { Write-Warning "Could not close benchmark process $($p.Id)." }
    }
    if ($main) {
        $identityKey=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($identityPath,$true)
        if ($identityKey) {
            $empty=$false
            try {
                $testIcon=Join-Path $app 'chatdesk.ico'
                $currentIcon=$identityKey.GetValue('IconUri')
                # Restore only if this run owns the current values.
                if ($currentIcon -eq $testIcon) {
                    foreach ($name in @('DisplayName','IconUri')) {
                        if ($original.ContainsKey($name)) { $identityKey.SetValue($name,$original[$name][0],$original[$name][1]) }
                        else { $identityKey.DeleteValue($name,$false) }
                    }
                    $empty=($identityKey.ValueCount -eq 0 -and $identityKey.SubKeyCount -eq 0)
                }
            } finally { $identityKey.Dispose() }
            if (!$identityExisted -and $empty) {
                $parent=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($identityParent,$true)
                if ($parent) {
                    try { $parent.DeleteSubKey($identityLeaf,$false) }
                    finally { $parent.Dispose() }
                }
            }
        }
    }
    if ((Split-Path -Parent $root).TrimEnd('\') -eq ([IO.Path]::GetTempPath()).TrimEnd('\') -and (Split-Path -Leaf $root) -match '^chatdesk-mem-[a-f0-9]{32}$' -and (Test-Path -LiteralPath $root -PathType Container)) {
        try { Remove-Item -LiteralPath $root -Recurse -Force } catch { Write-Warning "Test profile retained at $root" }
    }
}
