Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$f = New-Object Windows.Forms.Form; $f.Text = 'ScrollWinForms'; $f.Size = '420,400'
$p = New-Object Windows.Forms.Panel; $p.AutoScroll = $true; $p.SetBounds(10,40,380,300); $f.Controls.Add($p)
$l = New-Object Windows.Forms.Label; $l.Text='empty'; $l.SetBounds(10,10,300,20); $f.Controls.Add($l)
$c = New-Object Windows.Forms.ComboBox; $c.DropDownStyle='DropDownList'; [void]$c.Items.AddRange(@('Alpha','Beta')); $c.SetBounds(310,8,80,22); $f.Controls.Add($c)
1..60 | % { $b = New-Object Windows.Forms.Button; $b.Text = "Item $_."; $b.SetBounds(10, 40*$_, 200, 30); $b.Add_Click({ $l.Text = "Click " + $this.Text }); $p.Controls.Add($b) }
$t = New-Object Windows.Forms.Timer; $t.Interval = 60000; $t.Add_Tick({ $f.Close() }); $t.Start(); [void]$f.ShowDialog()
