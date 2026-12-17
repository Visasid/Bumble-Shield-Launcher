param([string]$Candidate)
# Use Windows accessibility APIs on disposable GitHub-hosted runners only.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Hosted runner required' }
$runtime = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application"
if (!(Test-Path "$runtime\*\msedgewebview2.exe")) {
  Invoke-WebRequest -UseBasicParsing "https://go.microsoft.com/fwlink/p/?LinkId=2124703" -OutFile "$env:RUNNER_TEMP\webview.exe"
  $signature = Get-AuthenticodeSignature "$env:RUNNER_TEMP\webview.exe"
  if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {throw 'Invalid WebView2 installer signature'}
  Start-Process "$env:RUNNER_TEMP\webview.exe" -ArgumentList '/silent /install' -Wait
}
Get-ChildItem "$runtime\*\msedgewebview2.exe" | Select-Object FullName
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$versions = @(Get-ChildItem releases -Directory | Where-Object Name -Match '^v\d+\.\d+\.\d+$' | Sort-Object { [version]$_.Name.Substring(1) })
$from = $versions[-2].Name
$to = $versions[-1].Name
$folder = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ("Bumble Test " + [guid]::NewGuid()))
$file = 'bumble-shield-launcher.exe'
$exe = Join-Path $folder.FullName $file
function Assert-LauncherHash($release) {
    $line = Get-Content "releases/$release/SHA256SUMS" | Where-Object { $_.EndsWith("  $file") }
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $line.Substring(0,64)) { throw 'EXE hash mismatch' }
}
function Find-Launcher {
    Get-Process -Name 'bumble-shield-launcher' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
}
function Wait-Element($process, $label, $click) {
    $until = (Get-Date).AddSeconds(60)
    do {
        Start-Sleep -Milliseconds 500
        $process.Refresh()
        if ($process.HasExited) { throw "Early exit $($process.ExitCode)" }
        if (!$process.MainWindowHandle) { continue }
        $window = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
        $items = $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $items) {
            if ($item.Current.Name -notlike "*$label*" -or !$item.Current.IsEnabled) { continue }
            if ($click) {
                $pattern = $null
                if (!$item.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) { continue }
                $pattern.Invoke()
            }
            Write-Host "Found $label"
            return
        }
    } while ((Get-Date) -lt $until)
    Write-Host "Window $($process.MainWindowTitle), elements $($items.Count)"
    $items | ForEach-Object { $_.Current.Name } | Select-Object -First 40
    throw "Missing $label"
}
if ($Candidate) {
    $exe = (Resolve-Path -LiteralPath $Candidate).Path
    $from = 'v' + (Get-Content -Raw package.json | ConvertFrom-Json).version
} else {
    Invoke-WebRequest -UseBasicParsing "https://github.com/$env:GITHUB_REPOSITORY/releases/download/$from/$file" -OutFile $exe
    Assert-LauncherHash $from
}
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $folder.FullName 'profile'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
$watch = [Diagnostics.Stopwatch]::StartNew()
$app = Start-Process $exe -PassThru -WorkingDirectory $folder.FullName
try {
    Wait-Element $app $from.Substring(1) $false
    Write-Host "First UI ready in $($watch.ElapsedMilliseconds) ms"
    Wait-Element $app 'Настройки' $true
    if ($Candidate) {
        Wait-Element $app 'Обновление лаунчера' $false
        Write-Host "Main process working set bytes $($app.WorkingSet64)"
        return
    }
    Wait-Element $app $to.Substring(1) $false
    Wait-Element $app 'Обновить и перезапустить' $true
    if (!$app.WaitForExit(120000) -or $app.ExitCode -ne 0) { throw 'Previous process failed to exit' }
    $new = Find-Launcher
    if (!$new -or $new.Id -eq $app.Id) { throw 'Missing replacement process' }
    Wait-Element $new $to.Substring(1) $false
    Assert-LauncherHash $to
    Start-Sleep -Seconds 4
    if (Get-ChildItem $folder.FullName -Directory -Filter '.bumble-update-*') { throw 'Backup not cleaned up' }
    Write-Host "Restart confirmed $from -> $to, hash verified"
} finally {
    Get-Process -Name 'bumble-shield-launcher' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
}
