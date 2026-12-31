#requires -Version 7.4
param([string] $Tag)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$target = 'x86_64-pc-windows-msvc'

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'osl-player').version
    if (!$version) { throw 'Cannot find osl-player in Cargo metadata.' }
    if ($Tag -and $Tag -cne "v$version") {
        throw "Expected tag v$version from Cargo.toml, got $Tag."
    }

    cargo build --release --locked --target $target
    cargo test --release --locked --target $target

    $dumpbin = (Get-Command dumpbin.exe -ErrorAction SilentlyContinue).Source
    if (!$dumpbin) {
        $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
        $dumpbin = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' |
            Select-Object -First 1
    }
    if (!$dumpbin) { throw 'Install the Visual Studio C++ x64 build tools.' }

    $bin = Join-Path $metadata.target_directory "$target\release"
    $files = @("$bin\osl-player.exe", "$bin\osl-player-gui.exe")
    foreach ($file in $files) {
        $imports = & $dumpbin /nologo /dependents $file
        $runtime = $imports -match '(vcruntime|msvcp\d|ucrtbase|api-ms-win-crt-).*\.dll'
        if ($runtime) { throw "$file requires a separate C runtime: $runtime" }
    }

    $dist = New-Item -ItemType Directory -Force -Path 'target/dist'
    $name = "osl-player-v$version-windows-x64.zip"
    $archive = Join-Path $dist.FullName $name
    $contents = $files + @('LICENSE', 'NOTICE.txt')
    Compress-Archive -LiteralPath $contents -DestinationPath $archive -Force
    Get-FileHash -LiteralPath $archive -Algorithm SHA256 | Format-List
    if ($env:GITHUB_OUTPUT) {
        "tag=v$version" >> $env:GITHUB_OUTPUT
        "archive=$name" >> $env:GITHUB_OUTPUT
    }
} finally {
    Pop-Location
}
