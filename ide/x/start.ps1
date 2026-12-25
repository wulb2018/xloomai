# Windows 窗口适配。X 的主控线是唯一能改源码、调用模型和决定发布的地方。
param([string]$Image = '')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework
$utf = [Text.UTF8Encoding]::new($false)
$launcher = $PSCommandPath
$root = if ($env:X_STUDIO_HOME) { $env:X_STUDIO_HOME } else { "$env:USERPROFILE\xloom-studio" }
$group = if ($env:X_STUDIO_KEY_GROUP) { $env:X_STUDIO_KEY_GROUP } else { 'x-studio' }
$catalog = Get-Content -LiteralPath "$PSScriptRoot\providers.json" -Raw -Encoding UTF8 | ConvertFrom-Json
$window = [Windows.Markup.XamlReader]::Parse([IO.File]::ReadAllText("$PSScriptRoot\window.xaml"))
$window.Icon = [Windows.Media.Imaging.BitmapFrame]::Create([uri]"$PSScriptRoot\X-IDE.ico")
foreach ($name in 'Prompt','Hint','Mark','Action','Glyph','Result','Report','Setup','Vendor','Destination','Model','Secret','Save','Cancel') {
    Set-Variable -Name $name -Value $window.FindName($name)
}
$mic = $Glyph.Data
$menu = $Mark.ContextMenu
$timer = [Windows.Threading.DispatcherTimer]::new()
$timer.Interval = [TimeSpan]::FromMilliseconds(80)
$profiles = @{}
$selected = ''
$activeModel = ''
$busy = $false
$pending = $false
$worker = $null
$parked = $null
$replacement = ''
$appDraft = ''
$ideDraft = ''
$recognizer = $null

function Show-Report([string]$message) {
    $Report.Text = $message
    $Result.Visibility = 'Visible'
    $Report.ScrollToHome()
}

function Update-Button {
    $Hint.Visibility = if ($Prompt.Text) { 'Collapsed' } else { 'Visible' }
    if ($busy -or $recognizer) {
        $Glyph.Data = 'M7 7H17V17H7Z'
        $Action.ToolTip = '停止'
    } elseif ($Prompt.Text) {
        $Glyph.Data = 'M19 5V14H5 M10 9L5 14L10 19'
        $Action.ToolTip = '发送'
    } else {
        $Glyph.Data = $mic
        $Action.ToolTip = '语音输入'
    }
    [Windows.Automation.AutomationProperties]::SetName($Action, $Action.ToolTip)
}

function Start-XHost([string[]]$Options) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = "$PSScriptRoot\xhost.exe"
    $info.Arguments = ($Options | ForEach-Object {
        if ($_.Contains('"')) { throw '参数里含有引号。' }
        '"' + $_ + '"'
    }) -join ' '
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $utf
    $info.StandardErrorEncoding = $utf
    return [Diagnostics.Process]::Start($info)
}

function Close-Session {
    $timer.Stop()
    if ($worker) {
        if (!$worker.HasExited) {
            $worker.StandardInput.Close()
            $null = $worker.WaitForExit(1500)
        }
        $worker.Dispose()
        $script:worker = $null
    }
}

function Open-Session {
    Close-Session
    $options = @('--control')
    if ($Image) {
        if ($Image -cnotmatch '^[0-9]+/work\.App\.xs$') { throw '应用镜像名无效。' }
        $options += @('--state', "$root\state", "$root\scratch\build\$Image")
    } else {
        # 同一个控制目录只允许一个主控宿主，避免两份试编译交叉覆盖。
        $options += @('--state', "$root\session", '--allow-project', "xide.Studio.app=$root\app",
                      '--allow-project', "xide.Studio.scratch=$root\scratch",
                      '--allow-read', "xide.Studio.images=$root\scratch\build",
                      '--allow-project', "xide.Studio.buildbox=$root\buildbox",
                      '--allow-read', "xide.Studio.compiled=$root\buildbox\build",
                      '--allow-read', "xide.Studio.kit=$PSScriptRoot",
                      '--allow-program', "xide.Studio.compiler=$PSScriptRoot\x.exe",
                      '--allow-write', "xide.Studio.desk=$root\desk",
                      '--allow-read', "xide.Studio.guide=$PSScriptRoot\guide")
        if ($selected) {
            $url = [uri]($catalog | Where-Object id -CEQ $selected).url
            $options += @('--allow-net', "$($url.Host):$($url.Port)")
            if ($url.Scheme -eq 'https') {
                $options += @('--key-group', $group, '--allow-key', "xide.Studio=$selected")
            }
        }
        $options += "$PSScriptRoot\xide.Studio.xs"
    }
    $script:worker = Start-XHost $options
    $script:errors = $worker.StandardError.ReadToEndAsync()
    $script:reading = $worker.StandardOutput.ReadLineAsync()
    $script:pending = $false
    $script:busy = $false
    Update-Button
    $timer.Start()
}

function Set-Mode {
    $Hint.Text = if ($Image) { '输入内容 · F2 修改应用' } else { '想做一个什么软件？' }
    $window.Title = if ($Image) { 'X · 应用' } else { 'X · 经纬' }
    foreach ($entry in $menu.Items) {
        if ($entry.Tag) { $entry.Visibility = if ($Image) { 'Collapsed' } else { 'Visible' } }
    }
    $Result.Visibility = 'Collapsed'
    $Prompt.Text = if ($Image) { $appDraft } else { $ideDraft }
    $Prompt.CaretIndex = $Prompt.Text.Length
    $null = $Prompt.Focus()
}

# F2 只切换输入发往哪个宿主。应用进程始终没有项目、模型和凭据权限。
function Switch-Window {
    if ($busy -or $recognizer -or $Setup.IsVisible) { return }
    if ($Image) {
        $script:appDraft = $Prompt.Text
        $timer.Stop()
        $script:parked = @{ worker=$worker; reading=$reading; errors=$errors; image=$Image }
        $script:worker = $null
        $script:Image = ''
        Open-Session
    } elseif ($parked) {
        $script:ideDraft = $Prompt.Text
        Close-Session
        $script:worker = $parked.worker
        $script:reading = $parked.reading
        $script:errors = $parked.errors
        $script:Image = $parked.image
        $script:parked = $null
        $timer.Start()
    }
    Set-Mode
}

function Send-Packet($packet) {
    $bytes = $utf.GetBytes((ConvertTo-Json -InputObject $packet -Depth 6 -Compress) + [char]10)
    $worker.StandardInput.BaseStream.Write($bytes,0,$bytes.Length)
    $worker.StandardInput.BaseStream.Flush()
}

function Send-Call($id, $strand, $tool, $arguments, $ms) {
    Send-Packet @{ id=$id; op='call'; strand=$strand; tool=$tool; args=$arguments; limit_ms=$ms }
}

function Save-Launcher {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$root\App.lnk")
    $link.TargetPath = "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe"
    $link.Arguments = '-NoProfile -STA -WindowStyle Hidden -File "' + $launcher + '" -Image ' + $Image
    $link.Save()
}

function Read-Session {
    while ($reading.IsCompleted) {
        $line = $reading.GetAwaiter().GetResult()
        if ($null -eq $line) {
            $reason = $errors.GetAwaiter().GetResult()
            Close-Session
            throw "宿主已停止。$reason"
        }
        $script:reading = $worker.StandardOutput.ReadLineAsync()
        $reply = $line | ConvertFrom-Json
        if ($reply.event -eq 'fault') { Show-Report $reply.reason }
        if ($reply.event -eq 'active' -and $Image) { Save-Launcher }
        if ($reply.id -eq 3) {
            $script:busy = $false
            Update-Button
            if ($reply.error) { Show-Report "换版失败，按 F2 回到智能体。$($reply.error)" }
            else {
                $script:Image = $replacement
                Save-Launcher
                Show-Report '已换上新版本。'
            }
        }
        if ($reply.id -eq 2) {
            $script:pending = $false
            if ($busy -and $reply.ok) { Show-Report $reply.ok }
        }
        if ($reply.id -ne 1) { continue }
        $script:busy = $false
        Update-Button
        if ($reply.error) {
            Show-Report $reply.error
            if (!$Image) { Close-Session; return }
        }
        elseif ($Image) { Show-Report $reply.ok }
        else {
            Show-Report $reply.ok.message
            $path = $reply.ok.image
            if ($path -cmatch '^[0-9]+/work\.App\.xs$') {
                if ($parked) {
                    Switch-Window
                    $script:replacement = $path
                    $script:busy = $true
                    Update-Button
                    Send-Packet @{ id=3; op='replace'; images=@("$root\scratch\build\$path") }
                } else {
                    Start-Process -WindowStyle Hidden -FilePath powershell.exe -ArgumentList @('-STA','-NoProfile','-File', ('"' + $launcher + '"'), '-Image', $path)
                    $window.Close()
                }
                return
            }
        }
    }
    if ($busy -and !$Image -and !$pending -and [DateTime]::UtcNow -gt $poll) {
        Send-Call 2 'xide.Studio' 'status' @{} 3000
        $script:pending = $true
        $script:poll = [DateTime]::UtcNow.AddMilliseconds(500)
    }
}

function Submit-Text([string]$value) {
    if ($busy -or $recognizer -or !$value.Trim()) { return }
    if (!$Image -and $value.Trim() -eq '/设置') {
        $Result.Visibility = 'Collapsed'
        $Setup.Visibility = 'Visible'
        $Vendor.SelectedValue = $selected
        $Model.Text = $activeModel
        if ($Prompt.Text.Trim() -eq '/设置') { $Prompt.Clear() }
        return
    }
    if ($Setup.Visibility -eq 'Visible') { return }
    if (!$worker) { Open-Session }
    if ($Image) { Send-Call 1 'work.App' 'reply' @{ input=$value } 30000 }
    else { Send-Call 1 'xide.Studio' 'submit' @{ input=$value; provider=$selected; model=$activeModel } 600000 }
    $script:busy = $true
    $script:poll = [DateTime]::UtcNow
    $Prompt.Clear()
    Show-Report '正在处理…'
    Update-Button
}

function Save-Profile {
    $item = $Vendor.SelectedItem
    if (!$item) { throw '请选择厂商或离线模式。' }
    $key = $item.id
    $value = $Model.Text.Trim()
    if ($key -and !$value) { throw '请填写模型名。' }
    if ($Secret.IsEnabled -and $Secret.SecurePassword.Length) {
        $address = ([uri]$item.url).Host
        $store = Start-XHost @('key','set',$key,'--group',$group,'--to',$address)
        try {
            $bytes = $utf.GetBytes($Secret.Password + [char]10)
            try { $store.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length) }
            finally { [Array]::Clear($bytes, 0, $bytes.Length) }
            $store.StandardInput.Close()
            $store.WaitForExit()
            if ($store.ExitCode) { throw $store.StandardError.ReadToEnd() }
        } finally { $Secret.Clear(); $store.Dispose() }
    }
    $script:selected = $key
    $script:activeModel = $value
    if ($key) { $profiles[$key] = @($value) + @($profiles[$key] | Where-Object { $_ -and $_ -ne $value }) }
    @{ selected=$selected; profiles=$profiles } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$root\settings.json" -Encoding UTF8
    $Setup.Visibility = 'Collapsed'
    Open-Session
    Show-Report "$($item.name)  $activeModel"
}

$Vendor.Add_SelectionChanged({
    $item = $Vendor.SelectedItem
    $Secret.Clear()
    if (!$item) { return }
    $Destination.Text = $item.url
    $Secret.IsEnabled = $item.url -like 'https://*'
    $Model.IsEnabled = [bool]$item.id
    $Model.ItemsSource = $profiles[$item.id]
    $Model.Text = ''
    if ($Model.Items.Count) { $Model.SelectedIndex = 0 }
})
$Save.Add_Click({ try { Save-Profile } catch { Show-Report $_.Exception.Message } })
$Cancel.Add_Click({ $Secret.Clear(); $Setup.Visibility = 'Collapsed' })
$timer.Add_Tick({
    try { Read-Session } catch {
        Close-Session
        $script:busy = $false
        Update-Button
        Show-Report $_.Exception.Message
    }
})
$Mark.Add_MouseLeftButtonDown({
    $point = $window.PointToScreen([Windows.Input.Mouse]::GetPosition($window))
    $window.DragMove()
    $end = $window.PointToScreen([Windows.Input.Mouse]::GetPosition($window))
    if (($end - $point).Length -lt 4) { $menu.IsOpen = $true }
})
foreach ($entry in $menu.Items) {
    if ($entry.Tag) {
        if ($Image) { $entry.Visibility = 'Collapsed' }
        $entry.Add_Click({ param($sender,$eventArgs) Submit-Text $sender.Tag })
    } elseif ($entry.Name -eq 'Quit') { $entry.Add_Click({ $window.Close() }) }
    elseif ($entry.Name -eq 'Minimize') { $entry.Add_Click({ $window.WindowState = 'Minimized' }) }
}
$Prompt.Add_TextChanged({ Update-Button })
$Prompt.Add_PreviewKeyDown({
    param($sender,$eventArgs)
    if ($eventArgs.Key -eq 'Return' -and [Windows.Input.Keyboard]::Modifiers -eq 'None') {
        $eventArgs.Handled = $true
        Submit-Text $Prompt.Text
    }
})
function Stop-Action {
    if ($recognizer) {
        $recognizer.RecognizeAsyncCancel()
    } elseif ($busy) {
        Close-Session
        $script:busy = $false
        if ($Image) { Show-Report '已停止。' }
        else { Show-Report '已停止，请用 /源码 核对是否已经写入。' }
    } else {
        $Secret.Clear()
        $Setup.Visibility = 'Collapsed'
        $Result.Visibility = 'Collapsed'
    }
    Update-Button
}
$window.Add_PreviewKeyDown({
    param($sender,$eventArgs)
    if ($eventArgs.Key -eq 'Escape') { Stop-Action }
    if ($eventArgs.Key -eq 'F2' -and ($Image -or $parked)) {
        $eventArgs.Handled = $true
        Switch-Window
    }
})
$Action.Add_Click({
    if ($busy) { Stop-Action; return }
    if ($recognizer) { $recognizer.RecognizeAsyncStop(); return }
    if ($Prompt.Text) { Submit-Text $Prompt.Text; return }
    try {
        Add-Type -AssemblyName System.Speech
        $script:recognizer = [System.Speech.Recognition.SpeechRecognitionEngine]::new()
        $recognizer.LoadGrammar([System.Speech.Recognition.DictationGrammar]::new())
        $recognizer.SetInputToDefaultAudioDevice()
        $recognizer.add_RecognizeCompleted({
            param($sender,$eventArgs)
            if (!$eventArgs.Cancelled -and $eventArgs.Result) { $Prompt.Text = $eventArgs.Result.Text }
            $sender.Dispose()
            $script:recognizer = $null
            $Result.Visibility = 'Collapsed'
            Update-Button
            $null = $Prompt.Focus()
        })
        $recognizer.RecognizeAsync()
        Show-Report '正在听 · 再按一次结束，Esc 取消'
        Update-Button
    } catch {
        if ($recognizer) { $recognizer.Dispose(); $script:recognizer = $null }
        Show-Report "无法使用 Windows 听写。$($_.Exception.Message)"
    }
})
try {
    $null = New-Item -ItemType Directory -Force -Path "$root\app","$root\scratch\build","$root\buildbox\build","$root\desk\skills"
    $Vendor.ItemsSource = @([pscustomobject]@{id='';name='离线';url='只使用本地命令'}) + $catalog
    if (Test-Path -LiteralPath "$root\settings.json") {
        $config = Get-Content -Raw -Encoding UTF8 -LiteralPath "$root\settings.json" | ConvertFrom-Json
        foreach ($service in $catalog) {
            $id = $service.id
            $profiles[$id] = @($config.profiles.$id | Where-Object { $_ })
            if ($id -ceq $config.selected -and $profiles[$id].Count) {
                $selected = $id
                $activeModel = $profiles[$id][0]
            }
        }
    }
    Set-Mode
    Open-Session
    $window.Add_ContentRendered({ $null = $Prompt.Focus() })
    $null = $window.ShowDialog()
} catch {
    $null = [Windows.MessageBox]::Show($_.Exception.Message, 'X · 经纬')
} finally {
    Close-Session
    if ($parked) { $worker = $parked.worker; Close-Session }
    if ($recognizer) { $recognizer.Dispose() }
}
