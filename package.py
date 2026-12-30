"""Build the portable archive from an explicit list of release files."""
import plistlib
import shutil
import tempfile
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import zipfile

target = sys.argv[1] if len(sys.argv) > 1 else "x86_64-pc-windows-msvc"
mac = target == "aarch64-apple-darwin"
if not mac and target not in ("x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu"):
    raise SystemExit("Expected Windows x64 or macOS arm64")
meta = json.loads(subprocess.check_output([
    "cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target
]))
versions = {p["version"] for p in meta["packages"] if p["id"] in meta["workspace_members"]}
if len(versions) != 1:
    raise ValueError("Workspace version mismatch")
if os.environ.get("GITHUB_REF_TYPE") == "tag" and os.environ.get("GITHUB_REF_NAME") != "v" + next(iter(versions)):
    raise ValueError("Release tag does not match Cargo version")
src = Path(meta["target_directory"]) / target / "release"
files = {
    "WonRun.exe": src / "WonRun.exe",
    "LuaEx/WonRun.lua": Path("src/win/WonRun.lua"),
    "README.md": Path("README.md"),
    "LICENSE":Path("LICENSE"), "LICENSE-goz":Path("LICENSE-goz"),
    "WonRunService.exe":src/"WonRunService.exe",
    "resources/mark.svg":Path("resources/mark.svg"),
    **{f"skins/{name}.skn": Path(f"resources/skins/{name}.skn") for name in ("Compact", "Paths", "Ink")},
    **{f"screenshots/{name}.png": Path(f"screenshots/{name}.png") for name in ("search", "settings")},
    "NOTICE.md": Path("NOTICE.md"),
}
for plugin in ("cmdsample", "gesture"):
    files[f"plugins/{plugin}/{plugin}.dll"] = src / f"{plugin}.dll"

def check_pe(data, dll):
    offset = struct.unpack_from("<I", data, 60)[0]
    if data[:2] != b"MZ" or data[offset:offset+6] != b"PE\0\0\x64\x86":
        raise ValueError("Expected AMD64 image")
    flags, magic = struct.unpack_from("<HH", data, offset+22)
    if magic != 0x20b or bool(flags & 0x2000) != dll or not flags & 2:
        raise ValueError("Wrong PE type")
    if any(lib in data.lower() for lib in (b"vcruntime140", b"msvcp140", b"vcruntime140_1")):
        raise ValueError("Portable binaries must not require the Visual C++ redistributable")
    for marker in ["/Users/", "\\Users\\", "/home/", "/workspace/", "\\workspace\\"]:
        if any(marker.encode(enc) in data for enc in ("ascii", "utf-16le")):
            raise ValueError("Personal build path in release binary")

index = ["goz-core 0.9.0 MIT (modified) https://github.com/mustafaahci/goz/tree/5704a34c38c522f703a46b98ede83ef8addeb138"]
for p in meta["packages"]:
    if not p["source"]:
        continue
    name = p["name"]
    if name in ("goz-core","goz-winfs"):
        index.append(f"{name} {p['version']} MIT {p['source']}")
        continue
    root = Path(p["manifest_path"]).parent
    key = name + "-" + p["version"]
    index.append(f"{key}  {p['license']}  https://crates.io/crates/{name}/{p['version']}")
    notices = [f for f in root.iterdir() if f.is_file() and
               f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE", "COPYRIGHT"))]
    # Some crates omit the workspace license. Use the locked upstream revisions.
    if key in ("objc2-core-foundation-0.3.2", "objc2-core-services-0.3.2"):
        notices = [Path("resources/licenses/objc2-LICENSE.md")]
    if key == "plist-1.11.1":
        notices = [Path("resources/licenses/plist-LICENCE")]
    if not notices and name != "mlua-sys":
        raise ValueError("Review notices for " + key)
    for f in notices:
        files[f"licenses/{key}/{f.name}"] = f
    if name == "luajit-src":
        files["licenses/LuaJIT.txt"] = root / "luajit2/COPYRIGHT"
    if name == "mlua":
        files["licenses/mlua-sys.txt"] = root / "LICENSE"
    if name == "pinyin":
        files["licenses/pinyin-data.txt"] = root / "LICENSE"

def check_macho(exe):
    data = exe.read_bytes()
    if struct.unpack_from("<II", data) != (0xfeedfacf, 0x0100000c) or struct.unpack_from("<I", data, 12)[0] != 2:
        raise ValueError("Expected arm64 Mach-O executable")
    for marker in ["/Users/", "/workspace/", "/home/", str(Path.cwd()), str(Path.home())]:
        if any(marker.encode(enc) in data for enc in ("utf8", "utf-16le")):
            raise ValueError("Personal build path in Mach-O")
    deps = subprocess.check_output(["otool", "-L", exe], text=True).splitlines()[1:]
    if not deps or not all(lib.strip().startswith(("/System/Library/", "/usr/lib/")) for lib in deps):
        raise ValueError("Non-system dylib")
    print("arm64, clean paths, system dependencies:", len(deps))


def package_mac(out, version):
    with tempfile.TemporaryDirectory() as tmp:
        app = Path(tmp) / "WonRun.app"
        contents = app / "Contents"
        resources = contents / "Resources"
        exe = contents / "MacOS/WonRun"
        exe.parent.mkdir(parents=True)
        shutil.copyfile(src / "WonRun", exe)
        exe.chmod(0o755)
        check_macho(exe)
        for name, path in files.items():
            if name.startswith(("LuaEx/", "plugins/")) or name.endswith(".exe"):
                continue
            dest = resources / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, dest)
        (resources / "licenses/dependencies.txt").write_text("\n".join(sorted(index)) + "\n")
        icons = Path(tmp) / "AppIcon.iconset"
        icons.mkdir()
        subprocess.run(["xcrun", "swift", ".github/icon.swift", icons], check=True)
        subprocess.run(["iconutil", "-c", "icns", icons, "-o", resources / "AppIcon.icns"], check=True)
        (contents / "Info.plist").write_bytes(plistlib.dumps(dict(
            CFBundleName="WonRun", CFBundleIdentifier="com.woncc.WonRun",
            CFBundleExecutable="WonRun", CFBundlePackageType="APPL",
            CFBundleIconFile="AppIcon", CFBundleShortVersionString=version,
            CFBundleVersion=version, LSMinimumSystemVersion="14.0",
            LSUIElement=True, NSHighResolutionCapable=True)))
        identity = os.environ.get("WONRUN_SIGN_IDENTITY") or "-"
        subprocess.run(["codesign", "--force", "--deep", "--sign", identity, app], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
        check_macho(exe)
        subprocess.run(["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, out], check=True)
        with zipfile.ZipFile(out) as z:
            if (z.getinfo("WonRun.app/Contents/MacOS/WonRun").external_attr >> 16) & 0o777 != 0o755:
                raise ValueError("Executable mode lost")

version = next(iter(versions))
platform = "macos-arm64" if mac else "windows-x64"
out = Path(f"dist/WonRun-v{version}-{platform}.zip")
out.parent.mkdir(exist_ok=True)
if mac:
    package_mac(out, version)
else:
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for name, path in sorted(files.items()):
            data = path.read_bytes()
            if name.endswith((".exe", ".dll")):
                check_pe(data, name.endswith(".dll"))
            z.writestr("WonRun/" + name, data)
        z.writestr("WonRun/licenses/dependencies.txt", "\n".join(sorted(index)) + "\n")
        z.writestr("WonRun/LuaEx/sample/", b"")
with zipfile.ZipFile(out) as z:
    if z.testzip() is not None:
        raise ValueError("Failed archive integrity check")
digest = hashlib.sha256(out.read_bytes()).hexdigest()
out.with_suffix(".zip.sha256").write_bytes(f"{digest}  {out.name}\n".encode())
print(digest, out)
