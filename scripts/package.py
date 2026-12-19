"""Package locally built binaries. Run from the repository root."""
import hashlib
import json
import os
import plistlib
from pathlib import Path
import stat
import zipfile

version = "0.3.0"
target = Path("target")
out = target / "dist"
out.mkdir(exist_ok=True)
fonts = next((Path(os.getenv("CARGO_HOME",Path.home()/".cargo"))/"registry/src").glob("*/epaint_default_fonts-0.30.0/fonts"))
shared = {p.name:p.read_bytes() for p in [Path("asarus.json"),Path("README.md"),target/"mbr.bin",
    target/"bridge.bin",target/"bios.bin",fonts/"UFL.txt",fonts/"Hack-Regular.txt",fonts/"OFL.txt",fonts/"emoji-icon-font-mit-license.txt"]}
shared["BOOTX64.EFI"]=(target/"x86_64-unknown-uefi/release/asarus-boot.efi").read_bytes()
trace=target/"asarus-boot-trace.efi"
if trace.is_file():
    shared["ASARUS-TRACE.EFI"]=trace.read_bytes()
json.loads(shared["asarus.json"])
for platform,triple in [("Windows-x64",""),("Linux-x64","x86_64-unknown-linux-gnu"),("macOS-Intel","x86_64-apple-darwin")]:
    files=shared.copy()
    win=not triple
    mac="apple" in triple
    suffix=".exe" if win else ""
    release=target/triple/"release"
    app="Asarus.app/Contents/MacOS/asarus" if mac else "asarus"+suffix
    builder="asarus-image"+suffix
    files[app]=(release/("asarus"+suffix)).read_bytes()
    files[builder]=(release/"examples"/("image"+suffix)).read_bytes()
    for path in [app,builder]:
        magic=b'MZ' if win else b'\xcf\xfa\xed\xfe' if mac else b'\x7fELF'
        assert files[path].startswith(magic)
    if mac:
        files["Asarus.app/Contents/Info.plist"]=plistlib.dumps(dict(
            CFBundleName="Asarus", CFBundleIdentifier="org.asarus.desktop",CFBundleExecutable="asarus",
            CFBundlePackageType="APPL",CFBundleVersion=version,CFBundleShortVersionString=version,
            NSHighResolutionCapable=True,LSMinimumSystemVersion="11.0"))
    name=f"Asarus-{version}-{platform}"
    path=out/(name+".zip")
    with zipfile.ZipFile(path,'w',zipfile.ZIP_DEFLATED) as z:
        for key,data in files.items():
            info=zipfile.ZipInfo(name+"/"+key)
            info.create_system=3
            info.external_attr=(stat.S_IFREG|(0o755 if key in (app,builder) else 0o644))<<16
            z.writestr(info,data,compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(path) as z:
        assert z.testzip() is None
        assert (z.getinfo(name+"/"+app).external_attr>>16)&0o111
    print(path,hashlib.sha256(path.read_bytes()).hexdigest())
