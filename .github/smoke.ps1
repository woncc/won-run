# Run the extracted launcher on an isolated Windows runner.
param([Parameter(Mandatory)][string]$Archive, [string]$ExpectedHash)
$ErrorActionPreference = 'Stop'
$hash = (Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash
if ($hash -ne ((Get-Content -LiteralPath "$Archive.sha256" -Raw) -split '\s+')[0] -or
    ($ExpectedHash -and $hash -ne $ExpectedHash)) { throw 'Unexpected archive digest' }
Write-Host "SHA-256 $hash"

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class LauncherSmoke {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int msg, int w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int msg, int w, string l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, int msg, int w, StringBuilder l);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, int msg, int w, IntPtr l);

    static void WaitFor(Process p, Func<bool> ready, string step) {
        var timer = Stopwatch.StartNew();
        while (!ready()) {
            if (p.HasExited || timer.Elapsed.TotalSeconds > 20) throw new Exception("Failed: " + step);
            Thread.Sleep(50);
        }
    }

    public static void Run(Process p) {
        IntPtr h = IntPtr.Zero;
        WaitFor(p, () => {
            h = FindWindow("WonRun_MainFrame", null);
            int pid;
            return GetWindowThreadProcessId(h, out pid) != 0 && pid == p.Id && GetDlgItem(h, 11) != IntPtr.Zero;
        }, "startup");
        var edit = GetDlgItem(h, 10);
        var list = GetDlgItem(h, 11);
        Func<int,string> label = i => {
            var text = new StringBuilder(32768);
            SendMessage(list, 0x189, i, text); // LB_GETTEXT
            return text.ToString().Split('\t')[0];
        };
        Func<int,int> height = i => (int)SendMessage(list, 0x1A1, i, IntPtr.Zero);
        Func<int,int> data = i => (int)SendMessage(list, 0x199, i, IntPtr.Zero);
        SendMessage(edit, 12, 0, "e: wrsmoke7391");
        WaitFor(p, () => label(0) == "wrsmoke7391.txt", "file search");
        int fileHeight = height(0);
        SendMessage(edit, 12, 0, "wrsmoke7391");
        WaitFor(p, () => label(0) == "wrsmoke7391" && label(1) == "wrsmoke7391.txt", "mixed search");
        if (GetDlgItem(h, 10) != edit || GetDlgItem(h, 11) != list ||
            height(0) <= 0 || height(0) >= fileHeight || height(1) != fileHeight ||
            data(0) != 0 || data(1) != 1) throw new Exception("Unexpected mixed list layout");
        Console.WriteLine("Search OK. Reused controls, command/file heights: {0}/{1}", height(0), height(1));
        SendMessage(edit, 12, 0, "0.1+0.2");
        WaitFor(p, () => {
            var text = new StringBuilder(128);
            SendMessage(GetDlgItem(h, 14), 13, text.Capacity, text);
            return text.ToString().Contains("0.3");
        }, "decimal quick slot");
        SendMessage(edit, 12, 0, "wrsmoke7391");
        WaitFor(p, () => label(0) == "wrsmoke7391" && label(1) == "wrsmoke7391.txt", "restore list indices");
        Console.WriteLine("Quick slot OK");
        PostMessage(h, 0x8002, 0, IntPtr.Zero);
        if (!p.WaitForExit(10000) || p.ExitCode != 0) throw new Exception("Launcher exit failed");
    }
}
'@

$temp = Join-Path ([IO.Path]::GetTempPath()) ("wonrun-" + [guid]::NewGuid())
$proc = $null
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath $temp
    $app = Join-Path $temp WonRun
    $files = Join-Path $temp samples
    New-Item -ItemType Directory -Path $files, "$app\config" | Out-Null
    Set-Content "$files\wrsmoke7391.txt" -Value 'fixture' -Encoding Ascii
    Set-Content "$app\LuaEx\sample\smoke.lua" -Value 'AddCommand("wrsmoke7391", "notepad.exe")' -Encoding Ascii
    @"
[Config]
ConfigVersion=2
CheckUpdates=0
ShowTrayIcon=0
HideOnDeactivate=0
EnglishOnShow=0
HotKey=
LastItemHotKey=
[Files]
Mode=normal
Roots=$files
Live=0
"@ | Set-Content "$app\config\WonRun.ini" -Encoding UTF8
    $proc = Start-Process "$app\WonRun.exe" -WorkingDirectory $app -PassThru
    [LauncherSmoke]::Run($proc)
} finally {
    if ($proc -and !$proc.HasExited) { $proc.Kill(); $proc.WaitForExit() }
    if (Test-Path $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
}
