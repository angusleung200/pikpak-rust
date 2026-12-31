$ErrorActionPreference = 'Stop'
$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
if ($LASTEXITCODE -ne 0) { throw 'Could not read the package version' }
$stage = Join-Path $env:RUNNER_TEMP ("PikPak Rust " + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
New-Item -ItemType Directory -Force -Path dist | Out-Null
$exe = Join-Path $stage 'pikpak-rust.exe'
$archive = Join-Path (Resolve-Path dist) "pikpak-rust-$version-windows-$env:ARCH.zip"
try {
    Copy-Item 'target/release/pikpak-rust.exe' $exe
    Copy-Item 'LICENSE', 'README.md', 'README.zh-Hant.md', 'README.zh-Hans.md' $stage
    python packaging/bundle.py windows --arch $env:ARCH --sdk 'C:\gst-sdk' --dest "$stage\runtime" --binary $exe
    if ($LASTEXITCODE -ne 0) { throw 'Failed to stage GStreamer' }
    python packaging/pikpak_cli.py windows $env:ARCH "$stage"
    if ($LASTEXITCODE -ne 0) { throw 'Failed to stage the official PikPak CLI' }
    # MSVC writes PDBs beside the executables. Only ship the tested worker.
    $tools = Join-Path $stage 'worker-build'
    New-Item -ItemType Directory -Force -Path "$tools\runtime\bin" | Out-Null
    rustc --edition=2024 -C opt-level=2 packaging/windows-update.rs -o "$tools\runtime\bin\pikpak-update.exe"
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build the portable updater' }
    rustc --edition=2024 --test packaging/windows-update.rs -o "$tools\worker-tests.exe"
    if ($LASTEXITCODE -ne 0) { throw 'Failed to compile updater tests' }
    & "$tools\worker-tests.exe"
    if ($LASTEXITCODE -ne 0) { throw 'Portable update tests failed' }
    Move-Item -LiteralPath "$tools\runtime\bin\pikpak-update.exe" -Destination "$stage\runtime\bin\pikpak-update.exe"
    Remove-Item -LiteralPath $tools -Recurse -Force

    # Check the files as extracted by a user without the development SDK.
    [System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $archive)
    $check = Join-Path $stage 'extracted'
    [System.IO.Compression.ZipFile]::ExtractToDirectory($archive, $check)
    $env:PATH = "$env:SystemRoot\system32;$env:SystemRoot"
    $env:LOCALAPPDATA = Join-Path $stage 'empty-cache'
    $env:GST_PLUGIN_SYSTEM_PATH_1_0 = 'Z:\missing'
    $env:GST_PLUGIN_PATH_1_0 = 'Z:\missing'
    $env:GST_PLUGIN_SCANNER_1_0 = 'Z:\missing.exe'
    $test = Start-Process -FilePath "$check\pikpak-rust.exe" -WorkingDirectory $check -ArgumentList '--check-update-bundle', $version -Wait -PassThru
    if ($test.ExitCode -ne 0) { throw "Private runtime check failed: $($test.ExitCode)" }
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
