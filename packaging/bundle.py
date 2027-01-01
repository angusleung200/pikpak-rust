#!/usr/bin/env python3
"""Stage playback plug-ins and the libraries they need from a native build SDK."""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
PLUGINS = """
coreelements playback typefindfunctions app gio soup adaptivedemux2
isomp4 matroska avi flv ogg mpegpsdemux mpegtsdemux videoparsersbad libav
audioconvert audiofx audioparsers audioresample autodetect volume
videoconvertscale deinterlace jpeg png subparse
""".split()
EXTRAS = """
audiomixer audiorate compositor rawparse videorate videocrop videofilter
alaw mulaw apetag auparse flac icydemux id3demux mpg123 opus opusparse
speex taglib theora vorbis wavpack wavparse vpx aom dav1d
assrender dvdsub overlaycomposition pango gdkpixbuf imagefreeze
aiff realmedia multipart pbtypes tcp udp rtsp rtp rtpmanager
""".split()
AUDIO = {"linux": "pulseaudio", "macos": "osxaudio", "windows": "wasapi2"}


def resources(platform, root):
    # macOS treats loose files in the framework version directory as nested code.
    return root / "Resources" if platform == "macos" else root


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def copy(src, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dest)
    dest.chmod(0o755 if os.access(src, os.X_OK) else 0o644)
    return dest


def find(directories, names, required=True):
    for directory in directories:
        for name in names:
            item = directory / name
            if item.is_file():
                return item
    if required:
        raise FileNotFoundError(f"Missing {names[0]} in {directories}")


def plugins(platform, directories):
    required = PLUGINS + [AUDIO[platform]]
    optional = (
        EXTRAS
        + {"linux": ["alsa"], "macos": ["applemedia"], "windows": ["wasapi", "directsound"]}[
            platform
        ]
    )
    for name in required + optional:
        if platform == "windows":
            names = [f"gst{name}.dll", f"libgst{name}.dll"]
        else:
            names = (
                [f"libgst{name}.dylib", f"libgst{name}.so"]
                if platform == "macos"
                else [f"libgst{name}.so"]
            )
        src = find(directories, names, name in required)
        if src:
            yield src


def linux_dependencies(files, lib):
    # dpkg-shlibdeps derives ABI requirements for the non-bundled Ubuntu
    # libraries. Local SONAME overrides keep private GST libraries out of Depends.
    with tempfile.TemporaryDirectory() as tmp:
        debian = Path(tmp, "debian")
        debian.mkdir()
        (debian / "control").write_text(
            "Source: pikpak-rust\n\nPackage: pikpak-rust\nArchitecture: any\n", encoding="utf-8"
        )
        abi = []
        for path in sorted(lib.glob("libgst*.so.*")):
            name, version = path.name.split(".so.")
            abi.append(f"{name} {version} pikpak-rust\n")
        (debian / "shlibs.local").write_text("".join(abi), encoding="utf-8")
        result = output("dpkg-shlibdeps", "-O", "-xpikpak-rust", f"-l{lib}", *files, cwd=tmp)
        deps = next(
            line.split("=", 1)[1]
            for line in result.splitlines()
            if line.startswith("shlibs:Depends=")
        )
        if re.search(r"\b(?:lib)?gstreamer", deps):
            raise RuntimeError(f"Unbundled GStreamer dependency: {deps}")
        return deps


def ubuntu_dependencies(noble, resolute):
    """Each system must satisfy every dependency of its selected runtime."""
    # Ubuntu 24.04 ships base-files 13ubuntu*, 26.04 ships 14ubuntu*.
    # Keep this boundary in sync with launch.sh. The first alternative is
    # already satisfied only on the release that doesn't use the library.
    old, new = (set(clause.strip() for clause in deps.split(",")) for deps in (noble, resolute))
    if "" in old or "" in new:
        raise ValueError("Missing Ubuntu runtime dependencies")
    return ", ".join([
        *sorted(old & new),
        *(f"base-files (>= 14) | {dep}" for dep in sorted(old - new)),
        *(f"base-files (<< 14) | {dep}" for dep in sorted(new - old)),
    ])


def add_ubuntu26(root, depends, extra):
    if (extra / "architecture").read_text().strip() != output("dpkg", "--print-architecture"):
        raise ValueError("Ubuntu runtime architecture mismatch")
    source = extra / "runtime"
    if not (source / "gstreamer.manifest").is_file():
        raise ValueError("Missing Ubuntu 26.04 playback bundle")
    combined = ubuntu_dependencies(depends.read_text(), (extra / "depends").read_text())
    shutil.copytree(source, root / "ubuntu-26.04")
    depends.write_text(combined)


def linux(args, root):
    triplet = output("dpkg-architecture", "-qDEB_HOST_MULTIARCH")
    prefixes = [Path("/usr")]
    if args.sdk:
        prefixes.insert(0, args.sdk)
    dirs = [prefix / "lib" / triplet for prefix in prefixes]
    scanner = find(dirs, ["gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"])
    sources = list(plugins("linux", [d / "gstreamer-1.0" for d in dirs]))
    files = [args.binary, copy(scanner, root / "libexec/gstreamer-1.0" / scanner.name)]
    files += [copy(src, root / "lib/gstreamer-1.0" / src.name) for src in sources]
    sources.append(scanner)
    lib = root / "lib"
    # Only inspect ELF metadata. No need to run a staged executable to
    # discover dependencies, and no reliance on the developer's LD_LIBRARY_PATH.
    for path in files:
        needed = re.findall(r"\(NEEDED\).*?\[(libgst[^\]]+)\]", output("readelf", "-d", path))
        for name in needed:
            if not (lib / name).exists():
                if Path(name).name != name:
                    raise RuntimeError(f"Non-relocatable GStreamer library: {name}")
                src = find(dirs, [name])
                sources.append(src)
                files.append(copy(src, lib / name))
    # Include distro copyright texts and exact source versions for rebuilding.
    notices = root / "licenses"
    installed = [src for src in sources if src.is_relative_to("/usr")]
    package_names = set()
    if installed:
        owners = output("dpkg-query", "-S", *installed)
        package_names = {line.split(": ", 1)[0] for line in owners.splitlines() if ": " in line}
        for package in sorted(package_names):
            name = package.split(":")[0]
            copy(Path("/usr/share/doc") / name / "copyright", notices / (name + ".copyright"))
        info = output(
            "dpkg-query", "-W", "-f=${source:Package} ${source:Version}\n", *sorted(package_names)
        )
        (notices / "ubuntu-sources.txt").write_text(
            "\n".join(sorted(set(info.splitlines()))) + "\n", encoding="utf-8"
        )
    if args.sdk:
        for notice in (args.sdk / "share/doc").glob("*gstreamer*/copyright"):
            copy(notice, notices / (notice.parent.name + ".copyright"))
    if not any(notices.glob("*.copyright")):
        raise RuntimeError("Missing Ubuntu GStreamer copyright files")
    if args.depends:
        args.depends.write_text(linux_dependencies(files, lib), encoding="utf-8")


def macos_dependencies(path, arch):
    # Pinned universal SDK uses @rpath for its libraries. Inspect the target
    # slice and keep the SDK's relative lib, libexec and plug-in paths intact.
    for line in output("otool", "-arch", arch, "-L", path).splitlines():
        if " (compatibility version " not in line:
            continue
        dep = line.strip().split(" (compatibility version ", 1)[0]
        if dep.startswith(("/System/Library/", "/usr/lib/")) or Path(dep).name == path.name:
            continue
        if not dep.startswith("@rpath/") or ".." in Path(dep).parts:
            raise RuntimeError(f"Non-relocatable library in {path.name}: {dep}")
        relative = Path(dep[len("@rpath/") :])
        if relative.is_absolute():
            raise RuntimeError(f"Absolute library path in {path.name}: {dep}")
        yield relative


def macos(args, root, files):
    sdk = args.sdk
    framework = root.parent.parent
    copy(sdk / "Resources/Info.plist", root / "Resources/Info.plist")
    files.append(copy(sdk / "GStreamer", root / "GStreamer"))
    (root.parent / "Current").symlink_to(root.name)
    for name in ["Resources", "GStreamer"]:
        (framework / name).symlink_to("Versions/Current/" + name)
    # libsoup is opened by name by souphttpsrc, outside Mach-O's import table.
    soup = find([sdk / "lib"], ["libsoup-3.0.0.dylib"])
    files.append(copy(soup, root / "lib" / soup.name))
    # Traverse dependencies once, including dependencies of the plug-ins
    # and helpers. The main executable is signed with the outer application.
    files.insert(0, args.binary)
    for path in files:
        for dep in macos_dependencies(path, args.arch):
            if not (root / "lib" / dep).exists():
                files.append(copy(sdk / "lib" / dep, root / "lib" / dep))
        if path == args.binary:
            continue
        # Keep the requested CPU only, then sign every nested Mach-O before
        # signing the enclosing framework and application.
        if len(output("lipo", "-archs", path).split()) > 1:
            thin = path.with_name(path.name + ".thin")
            subprocess.run(["lipo", path, "-thin", args.arch, "-output", thin], check=True)
            thin.replace(path)
        else:
            subprocess.run(["lipo", path, "-verify_arch", args.arch], check=True)
        subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)


def msvc_tools(arch):
    """Use the matching Visual Studio redistributable, never System32."""
    vswhere = (
        Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    )
    vs = output(vswhere, "-latest", "-products", "*", "-property", "installationPath")
    if not vs:
        raise RuntimeError("No Visual Studio installation found")
    vc = Path(vs) / "VC"
    host = "arm64" if arch == "arm64" else "x64"
    tools = sorted((vc / "Tools/MSVC").glob("*/bin/Host*/*/dumpbin.exe"), reverse=True)
    # dumpbin can read PE files for either architecture.
    tool = next((p for p in tools if p.parent.name.lower() == host), None)
    crts = sorted((vc / "Redist/MSVC").glob(f"14.*/{host}/Microsoft.VC*.CRT"), reverse=True)
    if not tool or not crts:
        raise RuntimeError(f"Missing MSVC tools or {host} CRT redistributable under {vc}")
    return tool, crts[0]


def windows_dependencies(path, tool):
    # dumpbin also reports delay-loaded DLLs. Ignore headers and summaries.
    text = output(tool, "/nologo", "/dependents", path)
    return re.findall(r"(?im)^\s*([\w.+-]+\.dll)\s*$", text)


def windows_libraries(sdk, binary, files, tool, crt):
    # Windows resolves imports before Rust main can configure GStreamer.
    # Keep app-local DLLs beside the executable, including the TLS provider's
    # imports and libsoup, which is opened by name by souphttpsrc.
    libraries = {p.name.lower(): p for folder in [sdk / "bin", crt] for p in folder.glob("*.dll")}
    needed = {"soup-3.0-0.dll"}
    files = [binary, *files, libraries["soup-3.0-0.dll"]]
    for path in files:
        for name in windows_dependencies(path, tool):
            name = name.lower()
            if name in needed:
                continue
            if name in libraries:
                files.append(libraries[name])
                needed.add(name)
            elif name.startswith(("msvcp14", "vcruntime14", "concrt14", "gst", "glib-", "gio-")):
                raise RuntimeError(f"Missing redistributable {name} required by {path.name}")
    for name in sorted(needed):
        copy(libraries[name], binary.parent / libraries[name].name)
    return sorted(needed)


def desktop(args, root):
    sdk = args.sdk
    windows = args.platform == "windows"
    suffix = ".dll" if windows else ".so"
    scanner = "gst-plugin-scanner.exe" if windows else "gst-plugin-scanner"
    scanner_dir = Path("libexec/gstreamer-1.0")
    files = [copy(find([sdk / scanner_dir, sdk / "bin"], [scanner]), root / scanner_dir / scanner)]
    directory = Path("lib/gstreamer-1.0")
    for src in plugins(args.platform, [sdk / directory]):
        files.append(copy(src, root / directory / src.name))
    modules = Path("lib/gio/modules")
    for src in sorted((sdk / modules).glob("*" + suffix)):
        if any(name in src.name.lower() for name in ("openssl", "tls", "schannel")):
            files.append(copy(src, root / modules / src.name))
    if not (root / modules).is_dir():
        raise RuntimeError("No GIO TLS module in the SDK")
    data = resources(args.platform, root)
    for path in ["share/licenses", "share/glib-2.0/schemas"]:
        if (sdk / path).is_dir():
            shutil.copytree(sdk / path, data / path)
    if (sdk / "share/versions.txt").is_file():
        copy(sdk / "share/versions.txt", data / "share/versions.txt")
    if windows:
        dlls = windows_libraries(sdk, args.binary, files, *msvc_tools(args.arch))
        (root / "windows-dlls.txt").write_text("\n".join(dlls) + "\n", encoding="utf-8")
    else:
        macos(args, root, files)


def stage(args):
    root = args.dest.resolve()
    if root.exists() and any(root.iterdir()):
        raise RuntimeError(f"Bundle destination must be empty: {root}")
    root.mkdir(parents=True, exist_ok=True)
    args.binary = args.binary.resolve(strict=True)
    if args.sdk:
        args.sdk = args.sdk.resolve(strict=True)
    if args.platform != "linux" and (not args.sdk or not args.arch):
        raise ValueError("Windows and macOS require --sdk and --arch")
    if args.platform == "linux":
        linux(args, root)
    else:
        desktop(args, root)
    data = resources(args.platform, root)
    for name in ["GSTREAMER.md", "LGPL-2.1.txt"]:
        copy(HERE / name, data / "licenses" / name)
    files = [p.relative_to(root).as_posix() for p in sorted(root.rglob("*")) if p.is_file()]
    (data / "gstreamer.manifest").write_text("\n".join(files) + "\n", encoding="utf-8")
    if args.platform == "linux" and args.ubuntu26:
        if not args.depends:
            raise ValueError("The Ubuntu release bundle requires --depends")
        add_ubuntu26(root, args.depends, args.ubuntu26)
    print(f"Bundled {len(files)} runtime files for {args.platform}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=AUDIO)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--dest", type=Path, required=True)
    parser.add_argument("--sdk", type=Path)
    parser.add_argument("--depends", type=Path)
    parser.add_argument("--ubuntu26", type=Path, help="Additional native Ubuntu 26.04 runtime and dependency metadata")
    parser.add_argument("--arch", choices=["x86_64", "arm64"])
    stage(parser.parse_args())
