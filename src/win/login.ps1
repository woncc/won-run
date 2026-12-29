# Called only when the user saves a changed login setting.
$ErrorActionPreference = 'Stop'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$name = "WonRun-$sid"
$exe = $env:WONRUN_LOGIN_EXE
$scheduler = New-Object -ComObject Schedule.Service
$scheduler.Connect()
$root = $scheduler.GetFolder('\')
$existing = $null
try { $existing = $root.GetTask($name) } catch {
    $failure = $_.Exception
    while ($failure.InnerException) { $failure = $failure.InnerException }
    if ($failure.HResult -ne -2147024894) { throw }
}
if ($existing) {
    $def = $existing.Definition
    $action = $def.Actions.Item(1)
    if ($def.RegistrationInfo.Description -ne 'WonRun interactive login' -or
        $def.Actions.Count -ne 1 -or $action.Path -ne $exe -or $action.Arguments -ne '-min') {
        throw 'Conflicting task'
    }
    if ($env:WONRUN_LOGIN_ACTION -eq 'remove') { $root.DeleteTask($name,0) }
    elseif ($env:WONRUN_LOGIN_ACTION -eq 'create') { throw 'Already exists' }
} elseif ($env:WONRUN_LOGIN_ACTION -eq 'create') {
    $def = $scheduler.NewTask(0)
    $def.RegistrationInfo.Description = 'WonRun interactive login'
    $def.Principal.UserId = $sid
    $def.Principal.LogonType = 3
    $def.Principal.RunLevel = 0
    $def.Settings.DisallowStartIfOnBatteries = $false
    $def.Settings.StopIfGoingOnBatteries = $false
    $def.Settings.ExecutionTimeLimit = 'PT0S'
    $def.Settings.MultipleInstances = 2
    $trigger = $def.Triggers.Create(9)
    $trigger.UserId = $sid
    $action = $def.Actions.Create(0)
    $action.Path = $exe
    $action.Arguments = '-min'
    $action.WorkingDirectory = [IO.Path]::GetDirectoryName($exe)
    $null = $root.RegisterTaskDefinition($name,$def,2,$sid,$null,3,$null)
}
