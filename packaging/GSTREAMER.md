# Bundled media runtime

The packaged application loads a private, dynamically linked copy of GStreamer.
The application license covers PikPak Rust. The libraries, plug-ins and scanner
retain their own licenses. See LGPL-2.1.txt, gstreamer.manifest and the license
files shipped with the runtime. No GStreamer development SDK is needed to run
the application.

Starting with v0.17.1 the public Ubuntu DEB contains two playback trees.
Ubuntu 24.04 uses `runtime/` and Ubuntu 26.04 uses `runtime/ubuntu-26.04/`.
Each has its own manifest, scanner, libraries, plug-ins, copyright notices and
source version list in `licenses/ubuntu-sources.txt`. Both use the same CLI.

- [GStreamer project and licenses](https://gstreamer.freedesktop.org/documentation/frequently-asked-questions/licensing.html)
- [Upstream source distributions](https://gstreamer.freedesktop.org/src/)
- [Source archives and build recipes for the Windows and macOS distributions](https://gstreamer.freedesktop.org/data/pkg/src/1.28.10/cerbero-1.28.10.tar.xz)
- [Ubuntu source packages](https://launchpad.net/ubuntu/+source/gstreamer1.0)

Replace the runtime as a unit with a compatible build for the same architecture.
Keep the layout recorded in the manifest. Modified macOS bundles require a new
signature. The bundled copy is updated through PikPak Rust packages.
