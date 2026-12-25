# Local developer configuration only. No network calls, logs or clipboard access.
param([switch]$Player)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,System.Security
[Windows.Forms.Application]::EnableVisualStyles()
$dir = Join-Path $env:LOCALAPPDATA 'ALBW'
$dest = Join-Path $dir $(if ($Player) { 'eos-player.dat' } else { 'eos-dev.dat' })
$form = New-Object Windows.Forms.Form
$form.Text = if ($Player) { 'ALBW • Client EOS destiné aux joueurs' } else { 'ALBW • Configuration Epic Online Services' }
$form.StartPosition = 'CenterScreen'
$form.ClientSize = [Drawing.Size]::new(666, 420)
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$form.Font = [Drawing.Font]::new('Segoe UI', 10)
$form.AutoScaleMode = 'Dpi'
function Add-EosLabel([string]$text, [int]$y, [int]$width=625) {
    $label = New-Object Windows.Forms.Label
    $label.Text = $text
    $label.SetBounds(20,$y,$width,27)
    $form.Controls.Add($label)
}
Add-EosLabel 'ALBW   /   Paramètres du produit   →   Identifiants du SDK' 18
$fields = @()
$names = @('Product ID','Sandbox ID','Deployment ID','Client ID','Client Secret')
foreach ($i in 0..4) {
    $y = 55 + 40*$i
    if ($i -ge 3) { $y += 38 }
    if ($i -eq 3) { Add-EosLabel 'Paramètres du produit   →   Clients   →   Client de jeu sans privilèges' 177 }
    Add-EosLabel $names[$i] ($y+3) 150
    $inputBox = New-Object Windows.Forms.TextBox
    $inputBox.SetBounds(175,$y,465,28)
    $inputBox.AccessibleName = $names[$i]
    $inputBox.UseSystemPasswordChar = $Player -or $i -eq 4
    $inputBox.TabIndex = $i
    $fields += $inputBox
    $form.Controls.Add($inputBox)
}
if ($Player) {
    $devFile = Join-Path $dir 'eos-dev.dat'
    if (Test-Path -LiteralPath $devFile -PathType Leaf) {
        $raw = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($devFile), $null, 'CurrentUser')
        try {
            $deployment = [Text.Encoding]::UTF8.GetString($raw).Split([char]10)
            if ($deployment.Count -ne 5) { throw 'Invalid local deployment' }
            foreach ($i in 0..2) { $fields[$i].Text = $deployment[$i] }
            $form.ActiveControl = $fields[3]
        } finally { [Array]::Clear($raw,0,$raw.Length) }
    }
    Add-EosLabel 'Ces cinq valeurs seront récupérables dans le module distribué aux joueurs.' 295
    Add-EosLabel 'Utilise un client de jeu dédié. Tout client serveur ou administrateur est exclu.' 320
} else {
    Add-EosLabel 'Utilise les trois identifiants du même déploiement de test.' 295
    Add-EosLabel 'Windows chiffre ces valeurs pour ton compte, en dehors du dépôt ALBW.' 320
}
$save = New-Object Windows.Forms.Button
$save.Text = 'Enregistrer et fermer'
$save.SetBounds(442,360,198,38)
$save.Add_Click({
    $values = @($fields | ForEach-Object { $_.Text.Trim() })
    foreach ($i in 0..4) {
        if ($values[$i] -cnotmatch '^[!-~]{8,64}$') {
            [void][Windows.Forms.MessageBox]::Show($form, ('Vérifie le champ ' + $names[$i]), 'ALBW')
            $fields[$i].Focus() | Out-Null
            return
        }
    }
    if ($Player -and $deployment -and ($values[3] -ceq $deployment[3] -or $values[4] -ceq $deployment[4])) {
        [void][Windows.Forms.MessageBox]::Show($form,'Utilise un client distinct du client de développement.', 'ALBW')
        return
    }
    if ((Test-Path -LiteralPath $dest) -and
        [Windows.Forms.MessageBox]::Show($form,'Remplacer la configuration locale existante ?', 'ALBW','YesNo') -ne 'Yes') { return }
    $bytes = [Text.Encoding]::UTF8.GetBytes(($values -join "`n"))
    try {
        $encrypted = [Security.Cryptography.ProtectedData]::Protect($bytes, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
        [void][IO.Directory]::CreateDirectory($dir)
        $temp = Join-Path $dir ([IO.Path]::GetRandomFileName())
        [IO.File]::WriteAllBytes($temp,$encrypted)
        if ([IO.File]::Exists($dest)) { [IO.File]::Replace($temp,$dest,$null) }
        else { [IO.File]::Move($temp,$dest) }
        $form.Close()
    } catch {
        [void][Windows.Forms.MessageBox]::Show($form, 'Échec de la sauvegarde locale. Vérifie les droits du dossier ALBW.', 'ALBW')
    } finally { [Array]::Clear($bytes,0,$bytes.Length) }
})
$form.Controls.Add($save)
$form.AcceptButton = $save
[void]$form.ShowDialog()
$form.Dispose()
