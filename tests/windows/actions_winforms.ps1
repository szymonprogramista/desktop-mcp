Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$f = New-Object Windows.Forms.Form; $f.Text = 'RustMcpTest'; $f.Size = '520,420'; $f.StartPosition = 'CenterScreen'
function Add($type, $name, $text, $x, $y, $w, $h) { $c = New-Object "Windows.Forms.$type"; $c.Name = $name; $c.AccessibleName = $text; if ($type -ne 'TextBox') { $c.Text = $text }; $c.SetBounds($x, $y, $w, $h); $f.Controls.Add($c); $c }
$field = Add TextBox field 'Field' 20 20 300 25
$multi = Add TextBox multi 'Note' 20 55 300 70; $multi.Multiline = $true; $multi.AcceptsTab = $true; $multi.AcceptsReturn = $true
$ok = Add Button save 'Save' 340 20 120 28
$late = Add Button later 'Save as' 340 55 120 28
$off = Add Button off 'Unavailable' 340 90 120 28; $off.Enabled = $false
$chk = Add CheckBox agree 'Agree' 20 135 120 25
$out = Add Label result 'empty' 20 165 440 25
$panel = Add Panel board 'Board' 20 200 440 150; $panel.BackColor = 'LightBlue'
$show = { param($t) $out.Text = $t; $out.AccessibleName = $t }
$ok.Add_Click({ & $show "Saved: $($field.Text)" })
$timer = New-Object Windows.Forms.Timer; $timer.Interval = 900
$timer.Add_Tick({ $timer.Stop(); & $show 'Done later' }); $late.Add_Click({ $timer.Start() })
$panel.Add_MouseDoubleClick({ & $show "Double $($_.Button)" })
$panel.Add_MouseClick({ if ($_.Button -ne 'Left') { & $show "Click $($_.Button)" } })
$panel.Add_MouseDown({ $script:sx = $_.X; $panel.Focus() })
$panel.Add_MouseUp({ if ([math]::Abs($_.X - $sx) -gt 20) { & $show "Drag $($_.X - $sx)" } })
$panel.Add_MouseWheel({ $script:wheel += $_.Delta; & $show "Wheel $script:wheel" })
$field.Add_KeyDown({ if ($_.KeyCode -eq 'Return') { & $show 'Enter' }; if ($_.Control -and $_.KeyCode -eq 'A') { $field.SelectAll() } })
$kill = New-Object Windows.Forms.Timer; $kill.Interval = 90000; $kill.Add_Tick({ $f.Close() }); $kill.Start()
[void]$f.ShowDialog()
