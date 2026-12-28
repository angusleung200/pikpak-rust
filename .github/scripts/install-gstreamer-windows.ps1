$ErrorActionPreference = 'Stop'
$version = '1.28.10'
switch ($env:RUNNER_ARCH) {
    'X64' {
        $arch = 'x86_64'
        $sha = '7c43ad886d746267f818e84aeaddafca1f7d41099a35ef0762b7bef181d3df11'
    }
    'ARM64' {
        $arch = 'arm64'
        $sha = '661c3954b81a86036ba988c5b387e9feeaec31920387a6a7d47f4408be92e69d'
    }
    default { throw "Unsupported runner: $env:RUNNER_ARCH" }
}
$file = "gstreamer-1.0-msvc-$arch-$version.exe"
$installer = Join-Path $env:RUNNER_TEMP $file
$root = 'C:\gst-sdk'
curl.exe --fail --location --retry 4 --silent --show-error --output $installer "https://gstreamer.freedesktop.org/data/pkg/windows/$version/msvc/$file"
if ($LASTEXITCODE -ne 0 -or (Get-FileHash $installer -Algorithm SHA256).Hash -ne $sha) {
    throw 'GStreamer download or checksum failed'
}
$setup = Start-Process -FilePath $installer -Wait -PassThru -ArgumentList @(
    '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CURRENTUSER','/TYPE=devel',"/DIR=$root"
)
if ($setup.ExitCode -ne 0) { throw "GStreamer setup returned $($setup.ExitCode)" }
Remove-Item $installer
"$root\bin" >> $env:GITHUB_PATH
"PKG_CONFIG_PATH=$root\lib\pkgconfig" >> $env:GITHUB_ENV
$env:PATH = "$root\bin;$env:PATH"
$env:PKG_CONFIG_PATH = "$root\lib\pkgconfig"
pkg-config --modversion gio-2.0 gstreamer-app-1.0 gstreamer-video-1.0
if ($LASTEXITCODE -ne 0) { throw 'Could not locate the GStreamer SDK' }
