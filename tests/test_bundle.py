"""Offline checks for packaging logic shared by the native build jobs."""

import hashlib
import importlib.util
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from types import SimpleNamespace
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "media_bundle", Path(__file__).resolve().parents[1] / "packaging/bundle.py"
)
bundle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bundle)

cli_spec = importlib.util.spec_from_file_location(
    "pikpak_cli", Path(__file__).resolve().parents[1] / "packaging/pikpak_cli.py"
)
cli = importlib.util.module_from_spec(cli_spec)
cli_spec.loader.exec_module(cli)


class CliTests(unittest.TestCase):
    def test_each_target_uses_its_own_pinned_binary_and_private_layout(self):
        assets = set()
        for system, vendor, destination, notices in [
            ("linux", "linux", "runtime/bin/pikpak", "runtime/licenses"),
            ("windows", "windows", "runtime/bin/pikpak.exe", "runtime/licenses"),
            ("macos", "darwin", "Helpers/pikpak", "Resources"),
        ]:
            for arch, suffix in [("x86_64", "amd64"), ("arm64", "arm64")]:
                name = f"pikpak_{vendor}_{suffix}" + (".exe" if system == "windows" else "")
                self.assertRegex(cli.LOCK["sha256"][name], "^[0-9a-f]{64}$")
                assets.add(name)
                with self.subTest(name=name), TemporaryDirectory() as temp:
                    root = Path(temp) / "PikPak Rust"
                    data = name.encode()
                    (Path(temp) / name).write_bytes(data)
                    with patch.dict(cli.LOCK["sha256"], {name: hashlib.sha256(data).hexdigest()}):
                        exe = cli.stage(system, arch, root, temp)
                    self.assertEqual(exe, root / destination)
                    self.assertEqual(exe.read_bytes(), data)
                    self.assertIn(name, (root / notices / "PIKPAK-CLI.txt").read_text())
        self.assertEqual(assets, set(cli.LOCK["sha256"]))
        self.assertEqual(cli.asset_name("linux", "amd64"), "pikpak_linux_amd64")
        self.assertEqual(cli.asset_name("linux", "aarch64"), "pikpak_linux_arm64")

    def test_bad_download_does_not_replace_a_working_cli(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            exe = root / "runtime/bin/pikpak"
            exe.parent.mkdir(parents=True)
            exe.write_bytes(b"previous")
            (root / "pikpak_linux_amd64").write_bytes(b"truncated")
            with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch"):
                cli.stage("linux", "amd64", root, temp)
            self.assertEqual(exe.read_bytes(), b"previous")
            self.assertEqual(list(exe.parent.iterdir()), [exe])


class BundleTests(unittest.TestCase):
    def test_deb_keeps_the_complete_dependency_set_for_each_ubuntu_runtime(self):
        old = "libc6 (>= 2.39), libavcodec60, libtheora0, libglib2.0-0t64 (>= 2.79.0)"
        new = "libc6 (>= 2.39), libavcodec62, libtheoradec2, libtheoraenc2, libglib2.0-0t64 (>= 2.81.1)"
        deps = bundle.ubuntu_dependencies(old, new).split(", ")
        self.assertEqual(deps.count("libc6 (>= 2.39)"), 1)
        for version, expected in [(13, old), (14, new)]:
            active = set()
            for dep in deps:
                if dep.startswith("base-files (>= 14) | ") and version >= 14:
                    continue
                if dep.startswith("base-files (<< 14) | ") and version < 14:
                    continue
                active.add(dep.split(" | ")[-1])
            self.assertEqual(active, set(expected.split(", ")))
        with self.assertRaises(ValueError):
            bundle.ubuntu_dependencies(old, "")

    def test_cannot_package_the_wrong_architecture_or_an_incomplete_runtime(self):
        with TemporaryDirectory() as tmp, patch.object(bundle, "output", return_value="amd64"):
            extra = Path(tmp)
            arch = extra / "architecture"
            arch.write_text("arm64\n")
            with self.assertRaisesRegex(ValueError, "architecture mismatch"):
                bundle.add_ubuntu26(extra / "output", extra / "deps", extra)
            arch.write_text("amd64\n")
            with self.assertRaisesRegex(ValueError, "Missing Ubuntu"):
                bundle.add_ubuntu26(extra / "output", extra / "deps", extra)

    def test_framework_resources_are_separate_from_code(self):
        with TemporaryDirectory() as temp, patch.object(bundle, "desktop"):
            for platform in ("macos", "windows"):
                root = Path(temp) / platform
                args = SimpleNamespace(
                    platform=platform, sdk=Path(temp), dest=root, arch="arm64", binary=Path(__file__)
                )
                bundle.stage(args)
                data = root / "Resources" if platform == "macos" else root
                manifest = data / "gstreamer.manifest"
                notice = data / "licenses/LGPL-2.1.txt"
                self.assertTrue(notice.is_file())
                self.assertIn(
                    notice.relative_to(root).as_posix(), manifest.read_text().splitlines()
                )
                if platform == "macos":
                    self.assertEqual(set(root.iterdir()), {data})

    def test_playback_plugins_are_required_in_each_native_layout(self):
        with TemporaryDirectory() as temp:
            for platform, audio in bundle.AUDIO.items():
                root = Path(temp) / platform
                root.mkdir()
                ext = {"linux": ".so", "windows": ".dll", "macos": ".dylib"}[platform]
                stem = "gst" if platform == "windows" else "libgst"
                for name in [*bundle.PLUGINS, audio, "unused"]:
                    (root / (stem + name + ext)).touch()
                chosen = list(bundle.plugins(platform, [root]))
                self.assertEqual(len(chosen), len(bundle.PLUGINS) + 1)
                (root / (stem + "libav" + ext)).unlink()
                with self.assertRaisesRegex(FileNotFoundError, "libav"):
                    list(bundle.plugins(platform, [root]))

    def test_macos_only_follows_relative_sdk_dependencies(self):
        def dependencies(*libs):
            text = "test.dylib:\n" + "".join(
                f"\t{lib} (compatibility version 1.0.0, current version 1.0.0)\n" for lib in libs
            )
            with patch.object(bundle, "output", return_value=text):
                return list(bundle.macos_dependencies(Path("test.dylib"), "arm64"))

        self.assertEqual(
            dependencies(
                "@rpath/test.dylib", "/usr/lib/libSystem.B.dylib", "@rpath/libgstreamer-1.0.0.dylib"
            ),
            [Path("libgstreamer-1.0.0.dylib")],
        )
        for name in ["/Library/Frameworks/libgst.dylib", "@rpath/../escape", "@rpath//tmp/out"]:
            with self.assertRaises(RuntimeError):
                dependencies(name)

    def test_windows_follows_dll_imports_and_keeps_the_runtime_local(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            sdk, crt, app = root / "SDK", root / "CRT", root / "PikPak Rust"
            for path in [sdk / "bin", crt, app]:
                path.mkdir(parents=True)
            for name in ["gstapp.dll", "gstbase.dll", "soup-3.0-0.dll", "unused.dll"]:
                (sdk / "bin" / name).touch()
            (crt / "vcruntime140.dll").touch()
            exe = app / "pikpak-rust.exe"
            imports = {
                exe.name: ["GSTAPP.dll", "KERNEL32.dll"],
                "gstapp.dll": ["gstbase.dll"],
                "gstbase.dll": ["gstapp.dll"],
                "soup-3.0-0.dll": ["VCRUNTIME140.dll"],
            }

            def dumpbin(tool, option, command, path):
                self.assertEqual(command, "/dependents")
                return "  Image has the following dependencies:\n" + "".join(
                    f"    {name}\n" for name in imports.get(path.name, [])
                )

            with patch.object(bundle, "output", side_effect=dumpbin):
                copied = bundle.windows_libraries(sdk, exe, [], "dumpbin", crt)
                self.assertEqual(
                    copied, ["gstapp.dll", "gstbase.dll", "soup-3.0-0.dll", "vcruntime140.dll"]
                )
                self.assertEqual(sorted(p.name for p in app.iterdir()), copied)
                (crt / "vcruntime140.dll").unlink()
                with self.assertRaisesRegex(RuntimeError, "vcruntime140"):
                    bundle.windows_libraries(sdk, exe, [], "dumpbin", crt)


if __name__ == "__main__":
    unittest.main()
