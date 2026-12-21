#Requires -Version 5.1
<#
.SYNOPSIS
    Install Lumen for this account, or remove a previous Lumen installation.
.DESCRIPTION
    Run Setup-Lumen.ps1 with -ContextMenu to include Explorer menu entries.
    The optional preview companion runs only when launched by the user.
    Use -Uninstall to remove owned items. Preferences and user files stay intact.
    Use -WhatIf to inspect the plan without writing files or registry entries.
#>
[CmdletBinding(SupportsShouldProcess = $true, DefaultParameterSetName = 'Install')]
param(
    [Parameter(ParameterSetName = 'Install')][switch]$ContextMenu,
    [Parameter(Mandatory, ParameterSetName = 'Remove')][switch]$Uninstall
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$owner = 'Lumen-8cb9c393-2edf-4934-89e5-d1a9db843350'

function Get-LumenFolder([string]$Name) {
    $path = [Environment]::GetFolderPath($Name)
    if ([string]::IsNullOrWhiteSpace($path) -or ![IO.Path]::IsPathRooted($path)) {
        throw "Windows did not return the $Name folder."
    }
    $path
}

function Assert-LumenRegularPath([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -Force -LiteralPath $Path
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing to change a linked item at $Path"
        }
    }
}

function Get-LumenHash([string]$Path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
}

function Test-LumenShortcut($Spec) {
    if (![IO.File]::Exists($Spec.Path)) { return $false }
    $link = $wsh.CreateShortcut($Spec.Path)
    return ($link.TargetPath -eq $exe -and $link.Arguments -ceq $Spec.Args -and
        $link.Description -ceq $Spec.Description -and $link.WorkingDirectory -eq $install)
}

function New-LumenShortcut($Spec) {
    $directory = [IO.Path]::GetDirectoryName($Spec.Path)
    $temporary = Join-Path $directory ("Lumen-" + [guid]::NewGuid() + ".lnk")
    try {
        $link = $wsh.CreateShortcut($temporary)
        $link.TargetPath = $exe
        $link.Arguments = $Spec.Args
        $link.Description = $Spec.Description
        $link.WorkingDirectory = $install
        $link.IconLocation = "$exe,0"
        $link.Save()
        [IO.File]::Move($temporary, $Spec.Path)
    } finally {
        if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) }
    }
}

function Get-LumenVerbs {
    foreach ($class in @('Directory', 'Directory\Background', 'Drive', '*')) {
        $file = $class -eq '*'
        $verb = if ($file) { 'Lumen.Preview' } else { 'Lumen.Open' }
        $label = if ($file) { 'Preview in Lumen' } else { 'Open in Lumen' }
        # A trailing dot keeps a drive root's final backslash from escaping
        # the closing quote in the Windows argument parser.
        $argument = if ($file) { '--peek "%1"' }
            elseif ($class -eq 'Directory\Background') { '"%V\."' }
            else { '"%1\."' }
        [pscustomobject]@{
            Key = "Software\Classes\$class\shell\$verb"
            Values = @{ '' = $label; Icon = ('"{0}",0' -f $exe); LumenOwner = $owner; MultiSelectModel = 'Single' }
            Command = ('"{0}" {1}' -f $exe, $argument)
        }
    }
}

function Get-LumenVerbState($Verb) {
    $key = $hkcu.OpenSubKey($Verb.Key)
    if ($null -eq $key) { return 'Absent' }
    try {
        if ($key.ValueCount -ne $Verb.Values.Count -or $key.SubKeyCount -ne 1) { return 'Other' }
        foreach ($name in $Verb.Values.Keys) {
            if ($key.GetValue($name) -cne $Verb.Values[$name]) { return 'Other' }
        }
        $cmd = $key.OpenSubKey('command')
        if ($null -eq $cmd) { return 'Other' }
        try {
            if ($cmd.ValueCount -ne 1 -or $cmd.SubKeyCount -ne 0 -or $cmd.GetValue('') -cne $Verb.Command) {
                return 'Other'
            }
        } finally { $cmd.Dispose() }
        return 'Owned'
    } finally { $key.Dispose() }
}

function New-LumenVerb($Verb) {
    $key = $hkcu.CreateSubKey($Verb.Key)
    try {
        if ($key.ValueCount -or $key.SubKeyCount) { throw "Menu already exists at $($Verb.Key)" }
        foreach ($name in $Verb.Values.Keys) { $key.SetValue($name, $Verb.Values[$name]) }
        $cmd = $key.CreateSubKey('command')
        try { $cmd.SetValue('', $Verb.Command) } finally { $cmd.Dispose() }
    } finally { $key.Dispose() }
}

function Remove-LumenVerb($Verb) {
    if ((Get-LumenVerbState $Verb) -ne 'Owned') { return }
    # No recursive deletion. Both leaf keys have been checked in full.
    $hkcu.DeleteSubKey($Verb.Key + '\command')
    $hkcu.DeleteSubKey($Verb.Key)
}

$programs = Join-Path (Get-LumenFolder LocalApplicationData) 'Programs'
$install = Join-Path $programs 'Lumen'
$exe = Join-Path $install 'Lumen.exe'
$receipt = Join-Path $install 'Lumen.install.json'
foreach ($path in @($programs, $install, $exe, $receipt)) { Assert-LumenRegularPath $path }
$owned = [IO.File]::Exists($receipt)
if ($owned) {
    $record = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
    if ($record.Owner -cne $owner -or $record.Hash -notmatch '^[0-9a-f]{64}$') {
        throw "Unrecognised installation record at $receipt"
    }
    if ([IO.File]::Exists($exe) -and (Get-LumenHash $exe) -ne $record.Hash) {
        throw "The installed executable has changed. Nothing was modified. Check $exe"
    }
} elseif ($Uninstall) {
    Write-Output 'No Lumen installation record found. Nothing was removed.'
    return
} elseif (Test-Path -LiteralPath $exe) {
    throw "A different file already exists at $exe"
}

$menu = Get-LumenFolder Programs
$desktop = Get-LumenFolder DesktopDirectory
$links = @(
    @{ Path = Join-Path $menu 'Lumen.lnk'; Args = ''; Description = 'Browse files with Lumen' }
    @{ Path = Join-Path $desktop 'Lumen.lnk'; Args = ''; Description = 'Browse files with Lumen' }
    @{ Path = Join-Path $menu 'Lumen Explorer companion.lnk'; Args = '--companion'
       Description = 'Preview a selected Explorer file with Ctrl+Alt+Space' }
)
$wsh = New-Object -ComObject WScript.Shell
$hkcu = [Microsoft.Win32.Registry]::CurrentUser
$verbs = @(if ($ContextMenu -or $Uninstall) { Get-LumenVerbs })
$missingLinks = @()
$missingVerbs = @()

# Refuse collisions before changing anything, even on an upgrade.
foreach ($link in $links) {
    Assert-LumenRegularPath $link.Path
    if (!(Test-Path -LiteralPath $link.Path)) {
        $missingLinks += $link
    } elseif (!$owned -or !(Test-LumenShortcut $link)) {
        if (!$Uninstall) { throw "Refusing to replace an existing shortcut at $($link.Path)" }
        Write-Warning "Keeping changed shortcut at $($link.Path)"
    }
}
foreach ($verb in $verbs) {
    $state = Get-LumenVerbState $verb
    if ($state -eq 'Absent') { $missingVerbs += $verb }
    elseif (!$owned -or $state -ne 'Owned') {
        if (!$Uninstall) { throw "Refusing to replace an existing menu at $($verb.Key)" }
        Write-Warning "Keeping changed menu at $($verb.Key)"
    }
}

if ($Uninstall) {
    if (!$PSCmdlet.ShouldProcess($install, 'Remove Lumen, its shortcuts and matching context menu entries')) { return }
    if ([IO.File]::Exists($exe) -and (Get-LumenHash $exe) -eq $record.Hash) {
        [IO.File]::Delete($exe)
    }
    foreach ($verb in $verbs) { Remove-LumenVerb $verb }
    foreach ($link in $links) {
        if (Test-LumenShortcut $link) { [IO.File]::Delete($link.Path) }
    }
    [IO.File]::Delete($receipt)
    if ([IO.Directory]::Exists($install) -and [IO.Directory]::GetFileSystemEntries($install).Length -eq 0) {
        [IO.Directory]::Delete($install, $false)
    }
    Write-Output 'Removed Lumen for this account. Preferences have been kept.'
    return
}

$source = Join-Path $PSScriptRoot 'Lumen.exe'
if (![IO.File]::Exists($source)) { $source = Join-Path $PSScriptRoot '..\target\release\lumen.exe' }
if (![IO.File]::Exists($source)) {
    throw 'Build the release executable or place Lumen.exe beside this script.'
}
$hash = Get-LumenHash $source
$plan = 'Install Lumen with Start Menu and Desktop shortcuts'
if ($ContextMenu) { $plan += ' and Explorer context menus' }
if (!$PSCmdlet.ShouldProcess($install, $plan)) { return }
[void][IO.Directory]::CreateDirectory($install)
$staging = Join-Path $install ([guid]::NewGuid().ToString())
$backup = $staging + '.backup'
$newRecord = $staging + '.json'
$changed = $false
$createdLinks = @()
$createdVerbs = @()
try {
    if (![IO.File]::Exists($exe) -or $hash -ne $record.Hash) {
        [IO.File]::Copy($source, $staging, $false)
        if ((Get-LumenHash $staging) -ne $hash) { throw 'Executable verification failed.' }
        if ([IO.File]::Exists($exe)) {
            if (!$owned -or (Get-LumenHash $exe) -ne $record.Hash) { throw "File changed at $exe" }
            [IO.File]::Replace($staging, $exe, $backup)
        } else { [IO.File]::Move($staging, $exe) }
        $changed = $true
    }
    foreach ($link in $missingLinks) {
        New-LumenShortcut $link
        $createdLinks += $link
        if (!(Test-LumenShortcut $link)) { throw "Shortcut verification failed at $($link.Path)" }
    }
    foreach ($verb in $missingVerbs) {
        New-LumenVerb $verb
        $createdVerbs += $verb
        if ((Get-LumenVerbState $verb) -ne 'Owned') { throw "Menu verification failed at $($verb.Key)" }
    }
    if ($changed) {
        $json = @{ Owner = $owner; Hash = $hash } | ConvertTo-Json
        [IO.File]::WriteAllText($newRecord, $json)
        if ($owned) { [IO.File]::Replace($newRecord, $receipt, $staging) }
        else { [IO.File]::Move($newRecord, $receipt) }
    }
} catch {
    foreach ($verb in $createdVerbs) { Remove-LumenVerb $verb }
    foreach ($link in $createdLinks) {
        if (Test-LumenShortcut $link) { [IO.File]::Delete($link.Path) }
    }
    if ($changed -and [IO.File]::Exists($exe) -and (Get-LumenHash $exe) -eq $hash) {
        if ([IO.File]::Exists($backup)) { [IO.File]::Replace($backup, $exe, $staging) }
        else { [IO.File]::Delete($exe) }
    }
    throw
} finally {
    foreach ($temporary in @($staging, $newRecord)) {
        if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) }
    }
}
if ([IO.File]::Exists($backup)) { [IO.File]::Delete($backup) }
Write-Output "Installed and verified $exe"
Write-Output 'Use Start Menu > Lumen Explorer companion for Ctrl+Alt+Space previews.'
