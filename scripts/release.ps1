#requires -Version 7.4
param([string] $Tag)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$target = (rustc -vV | Select-String '^host: (.+)$').Matches.Groups[1].Value
$platform = switch ($target) {
    'x86_64-pc-windows-msvc' { 'windows-x64' }
    'aarch64-pc-windows-msvc' { 'windows-arm64' }
    'x86_64-unknown-linux-gnu' { 'linux-x64' }
    'aarch64-unknown-linux-gnu' { 'linux-arm64' }
    'aarch64-apple-darwin' { 'macos-arm64' }
    'x86_64-apple-darwin' { 'macos-x64' }
    default { throw "Unsupported release host: $target" }
}

function Test-WindowsRuntime([string[]] $Files) {
    $dumpbin = (Get-Command dumpbin.exe -ErrorAction SilentlyContinue).Source
    if (!$dumpbin) {
        $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
        $arch = if ($target -eq 'aarch64-pc-windows-msvc') { 'arm64' } else { 'x64' }
        $dumpbin = & $vswhere -latest -products '*' -find "VC\Tools\MSVC\*\bin\Host$arch\$arch\dumpbin.exe" |
            Select-Object -First 1
    }
    if (!$dumpbin) { throw "Install the Visual Studio C++ build tools for $target." }

    foreach ($file in $Files) {
        $imports = & $dumpbin /nologo /dependents $file
        $runtime = $imports -match '(vcruntime|msvcp\d|ucrtbase|api-ms-win-crt-).*\.dll'
        if ($runtime) { throw "$file requires a separate C runtime: $runtime" }
    }
}

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'osl-player').version
    if (!$version) { throw 'Cannot find osl-player in Cargo metadata.' }
    $releaseTag = "release-$version"
    if ($Tag -and $Tag -cne $releaseTag) {
        throw "Expected tag $releaseTag from Cargo.toml, got $Tag."
    }

    cargo build --release --locked --target $target
    cargo test --release --locked --target $target

    $bin = Join-Path $metadata.target_directory "$target/release"
    $dist = New-Item -ItemType Directory -Force -Path 'target/dist'
    $extension = if ($IsWindows) { 'zip' } else { 'tar.gz' }
    $name = "osl-player-$releaseTag-$platform.$extension"
    $archive = Join-Path $dist.FullName $name
    if ($IsWindows) {
        $files = @("$bin/osl-player.exe", "$bin/osl-player-gui.exe")
        Test-WindowsRuntime $files
        $contents = $files + @('LICENSE', 'NOTICE.txt')
        Compress-Archive -LiteralPath $contents -DestinationPath $archive -Force
    } else {
        # Preserve executable permissions on both Unix binaries.
        tar -czf $archive -C $bin osl-player osl-player-gui -C $PWD.Path LICENSE NOTICE.txt
    }
    Get-FileHash -LiteralPath $archive -Algorithm SHA256 | Format-List
    if ($env:GITHUB_OUTPUT) {
        "tag=$releaseTag" >> $env:GITHUB_OUTPUT
        "archive=$name" >> $env:GITHUB_OUTPUT
    }
} finally {
    Pop-Location
}
