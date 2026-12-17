# ASCII for Windows PowerShell 5.1. From a saved script, pass -Version 1.2.3.
function Install-MasterControl {
    param([string]$Version, [switch]$Elevated)
    $ErrorActionPreference = 'Stop'
    $repo = 'https://github.com/dunkelherzmann/master-control/releases'
    $url = "$repo/latest/download"
    if ($Version) {
        if ($Version -cnotmatch '\Av?[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Expected -Version 1.2.3' }
        $Version = $Version.TrimStart('v')
        $url = "$repo/download/v$Version"
    }
    $policy = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy' -Name VerifiedAndReputablePolicyState -ErrorAction SilentlyContinue
    if ($policy.VerifiedAndReputablePolicyState -eq 1) {
        throw 'Smart App Control is on. Windows blocks this unsigned app. Nothing installed.'
    }
    function Test-Administrator {
        $principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
        $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    }
    $admin = Test-Administrator
    $folder = Join-Path $env:ProgramFiles 'Master Control'
    $target = Join-Path $folder 'Master Control.exe'
    if (!$admin) {
        if ($Elevated) { throw 'Administrator rights required for Program Files' }
        # Pass the same script in memory. Relaunch the app from this unelevated shell.
        $command = "function Install-MasterControl { $($MyInvocation.MyCommand.Definition) }; Install-MasterControl -Elevated -Version '$Version'"
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
        Write-Host 'Requesting administrator rights to install in Program Files'
        $child = Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -EncodedCommand $encoded" -Wait -PassThru
        if ($child.ExitCode -eq 10) { Start-Process $target }
        elseif ($child.ExitCode -ne 0) { throw 'Installation failed in the administrator window' }
        Write-Host "Installed $target"
        return
    }

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $work = Join-Path $env:ProgramFiles ("mc-install-" + [guid]::NewGuid())
    New-Item -ItemType Directory $work | Out-Null
    $client = New-Object Net.WebClient
    try {
        $sums = $client.DownloadString("$url/SHA256SUMS.txt")
        $entries = [regex]::Matches($sums, '(?m)^([a-fA-F0-9]{64})  (Master-Control-([0-9.]+)-windows-x86_64\.zip)\r?$')
        if ($entries.Count -ne 1) { throw 'Expected one Windows package' }
        $fields = $entries[0].Groups
        if ($Version -and $Version -ne $fields[3].Value) { throw 'Wrong release' }
        $name = $fields[2].Value
        $zip = Join-Path $work $name
        Write-Host "Downloading $name"
        $client.DownloadFile("$url/$name", $zip)
        if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $fields[1].Value) {
            throw 'Checksum mismatch. Nothing installed.'
        }
        Unblock-File -LiteralPath $zip
        Expand-Archive -LiteralPath $zip -DestinationPath $work
        $exe = Join-Path $work 'Master Control.exe'
        Unblock-File -LiteralPath $exe
        $session = (Get-Process -Id $PID).SessionId
        $apps = Get-Process -Name 'Master Control' -ErrorAction SilentlyContinue | Where-Object {
            $_.SessionId -eq $session -and $_.Path -eq $target -and $_.MainWindowHandle -ne 0
        }
        foreach ($app in $apps) {
            if (!$app.CloseMainWindow() -or !$app.WaitForExit(10000)) { throw 'Please close Master Control and retry' }
        }
        New-Item -ItemType Directory -Force $folder | Out-Null
        if (Test-Path $target) { [IO.File]::Replace($exe, $target, "$work\previous.exe") }
        else { [IO.File]::Move($exe, $target) }
        Write-Host "Installed $target"
    } finally {
        $client.Dispose()
        Remove-Item -LiteralPath $work -Recurse -Force
    }
    if ($apps) {
        if ($Elevated) { exit 10 }
        Start-Process $target
    }
}
Install-MasterControl @args
