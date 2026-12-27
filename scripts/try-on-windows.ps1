# Installs the app on a real Windows machine and uses it: record, edit, export, open the window.
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force out | Out-Null
$setup = (Get-Item dist/*-setup.exe).FullName
Start-Process $setup "/S" -Wait
$exe = "$env:LOCALAPPDATA\Programs\Zigframe\Zigframe.exe"
if (!(Test-Path $exe)) { throw "the installer did not put the app in place" }
$out = (Resolve-Path out).Path

function Zip($name, $arguments, $seconds) {
  $p = Start-Process $exe $arguments -PassThru -RedirectStandardOutput "$out\$name.txt" -RedirectStandardError "$out\$name.err.txt"
  $null = $p.Handle
  if (!$p.WaitForExit($seconds * 1000)) { $p.Kill(); throw "$name did not finish in $seconds s" }
  Write-Host "== $name (exit $($p.ExitCode))"
  Get-Content "$out\$name.txt", "$out\$name.err.txt"
  if ($p.ExitCode -ne 0) { throw "$name failed" }
}
Zip "devices" "devices" 60
Zip "record" "record --seconds 5 --fps 30 --out `"$out\take`"" 60
Zip "new" "new `"$out\p.zigframe`" `"$out\take`"" 60
Zip "export" "export `"$out\p.zigframe`" `"$out\video.mp4`"" 120
Zip "still" "still `"$out\p.zigframe`" 2 `"$out\still.png`"" 60
if ((Get-Item "$out\video.mp4").Length -lt 5000) { throw "the exported video is empty" }

# Hosted machines have no graphics driver, so the window may be refused there; report it only.
$p = Start-Process $exe -PassThru -RedirectStandardError "$out\window.err.txt"
Start-Sleep 10
$p.Refresh()
Write-Host "== window: running=$(!$p.HasExited) title='$($p.MainWindowTitle)'"
Get-Content "$out\window.err.txt"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$i.Save("$out\window.png")
if (!$p.HasExited) { $p.Kill() }
