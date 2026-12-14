# The Leash installer for Windows (PowerShell 5.1 or later).
#
#   irm https://nooticr.github.io/leash/install.ps1 | iex
#
# It downloads the archive from the latest GitHub release, checks it against
# the release's SHA256SUMS, and puts leash.exe in %LEASH_HOME%\bin (default:
# %USERPROFILE%\.leash\bin). It changes your PATH only when asked.
#
# Piped to iex there are no arguments, so the options are variables:
#   $env:LEASH_NO_MODIFY_PATH = "yes"   leave your user PATH alone (it is added by default)
#   $env:LEASH_UNINSTALL   = "yes"   remove Leash (and the PATH entry)
#   $env:LEASH_ALLOW_ROOT  = "yes"   run from an elevated (administrator) shell
#   $env:LEASH_HOME, $env:LEASH_VERSION, $env:LEASH_DOWNLOAD_URL, $env:LEASH_TARGET
# as a file, the same as switches:  .\install.ps1 -NoModifyPath -Uninstall -AllowRoot -Help
#
#   LEASH_HOME          where Leash goes (default: %USERPROFILE%\.leash)
#   LEASH_VERSION       a version, e.g. 1.0.0 (default: the latest)
#   LEASH_DOWNLOAD_URL  a base URL holding the archive and SHA256SUMS, in
#                       place of the GitHub release (used by the tests)

$ErrorActionPreference = 'Stop'

function Install-Leash {
    param([string[]]$Options)

    function Fail($m) { throw "leash-install: error: $m" }
    function Say($m) { Write-Host "leash-install: $m" }
    function Flag($switch, $var) {
        ($Options -contains $switch) -or ((Get-Item "env:$var" -ErrorAction SilentlyContinue).Value -eq 'yes')
    }

    if ($Options -contains '-Help' -or $Options -contains '-h' -or $Options -contains '--help') {
        Write-Host @"
The Leash installer (Windows)

  irm https://nooticr.github.io/leash/install.ps1 | iex

Options (as switches of the file, or as environment variables when piped):
  -NoModifyPath LEASH_NO_MODIFY_PATH=yes leave your user PATH alone
                                        (by default Leash is added to it)
  -Uninstall    LEASH_UNINSTALL=yes     remove Leash
  -AllowRoot    LEASH_ALLOW_ROOT=yes    run from an elevated shell (refused otherwise)
  -Help                                 this text

Environment: LEASH_HOME, LEASH_VERSION, LEASH_DOWNLOAD_URL, LEASH_TARGET
"@
        return
    }

    $modify = -not (Flag '-NoModifyPath' 'LEASH_NO_MODIFY_PATH')
    $uninstall = Flag '-Uninstall' 'LEASH_UNINSTALL'
    $allowRoot = Flag '-AllowRoot' 'LEASH_ALLOW_ROOT'

    $userHome = if ($env:USERPROFILE) { $env:USERPROFILE } else { $HOME }
    $leashHome = if ($env:LEASH_HOME) { $env:LEASH_HOME } else { Join-Path $userHome '.leash' }
    $binDir = Join-Path $leashHome 'bin'

    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -and -not $allowRoot) {
        Fail 'refusing to run elevated; run as your own user, or pass -AllowRoot (LEASH_ALLOW_ROOT=yes)'
    }

    function Remove-FromPath {
        $user = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (-not $user) { return $false }
        $parts = $user -split ';' | Where-Object { $_ -and ($_.TrimEnd('\') -ne $binDir.TrimEnd('\')) }
        $new = $parts -join ';'
        if ($new -ne $user) {
            [Environment]::SetEnvironmentVariable('Path', $new, 'User')
            return $true
        }
        return $false
    }

    if ($uninstall) {
        Say "removing Leash from $leashHome"
        Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $binDir 'leash.exe')
        Remove-Item -Force -ErrorAction SilentlyContinue $binDir, $leashHome
        if (Remove-FromPath) { Say 'removed the PATH entry' }
        if (Test-Path $leashHome) { Say "$leashHome still holds other files; it was left alone" }
        Say 'done.'
        return
    }

    $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    switch ($arch) {
        'AMD64' { }
        'ARM64' { Say 'ARM64 Windows: using the x86_64 build, which runs under emulation' }
        default { Fail "unsupported processor '$arch' (Leash for Windows is built for x86_64)" }
    }
    $target = if ($env:LEASH_TARGET) { $env:LEASH_TARGET } else { 'x86_64-pc-windows-msvc' }
    $archive = "leash-$target.zip"

    if ($env:LEASH_DOWNLOAD_URL) {
        $base = $env:LEASH_DOWNLOAD_URL.TrimEnd('/')
    } elseif ($env:LEASH_VERSION) {
        $v = $env:LEASH_VERSION.TrimStart('v')
        $base = "https://github.com/nooticr/leash/releases/download/v$v"
    } else {
        $base = 'https://github.com/nooticr/leash/releases/latest/download'
    }

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("leash-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Say "platform: $target"
        Say "downloading $base/$archive"
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile (Join-Path $tmp $archive)
        } catch {
            Fail "could not download $base/$archive`n  Is there a Leash release for $target (and for LEASH_VERSION, if you set it)?`n  See https://github.com/nooticr/leash/releases"
        }
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')
        } catch {
            Fail "could not download $base/SHA256SUMS, which the download is checked against"
        }

        $expected = $null
        foreach ($line in Get-Content (Join-Path $tmp 'SHA256SUMS')) {
            $f = $line -split '\s+', 2
            if ($f.Count -eq 2 -and ($f[1].TrimStart('*') -eq $archive)) { $expected = $f[0].ToLower(); break }
        }
        if (-not $expected) { Fail "SHA256SUMS has no line for $archive" }
        $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $tmp $archive)).Hash.ToLower()
        if ($expected -ne $actual) {
            Fail "checksum mismatch for $archive`n  expected $expected`n  got      $actual`n  Nothing was installed."
        }
        Say "checksum ok ($actual)"

        Expand-Archive -Path (Join-Path $tmp $archive) -DestinationPath (Join-Path $tmp 'x')
        $src = Join-Path $tmp "x\leash-$target\leash.exe"
        if (-not (Test-Path $src)) { Fail "the archive holds no leash-$target\leash.exe" }

        New-Item -ItemType Directory -Force -Path $binDir | Out-Null
        $dest = Join-Path $binDir 'leash.exe'
        Copy-Item -Force $src "$dest.new"
        Move-Item -Force "$dest.new" $dest
        Say "installed: $(& $dest --version)"
        Say "in $dest"
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
    }

    $onPath = ($env:Path -split ';' | Where-Object { $_.TrimEnd('\') -eq $binDir.TrimEnd('\') })
    if ($onPath) {
        Say "$binDir is already on your PATH"
    } elseif ($modify) {
        $user = [Environment]::GetEnvironmentVariable('Path', 'User')
        $new = if ($user) { "$user;$binDir" } else { $binDir }
        [Environment]::SetEnvironmentVariable('Path', $new, 'User')
        Say 'added Leash to your user PATH; open a new terminal to use it'
    } else {
        Say "to use it, add $binDir to your PATH. For this terminal:"
        Say "    `$env:Path = `"$binDir;`$env:Path`""
        Say 'For every terminal, run this installer again without LEASH_NO_MODIFY_PATH'
        Say 'and it will do that for you.'
    }
    Say 'try:  leash new hello; cd hello; leash run'
}

try {
    Install-Leash -Options $args
} catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    # Under iex, `exit` would close the user's shell: report and return.
    if ($MyInvocation.MyCommand.Path) { exit 1 }
}
