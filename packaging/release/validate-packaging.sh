#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
for script in build-common.sh fetch-llama.sh {linux,macos,release}/*.sh; do
    bash -n "$script"
    case $script in
        fetch-llama.sh|*/build-*|release/*) test -x "$script" || { echo "Not executable: $script" >&2; exit 1; } ;;
    esac
done
if [[ $(uname -s) == Darwin ]]; then
    plutil -lint macos/*.plist
fi
if command -v pwsh >/dev/null; then
    for ps in windows/*.ps1 ../crates/popcorn-desktop/src/install.ps1; do
        pwsh -NoProfile -NonInteractive -Command "
            \$errors = \$null
            \$null = [System.Management.Automation.Language.Parser]::ParseFile(
                (Resolve-Path '$ps').Path, [ref]\$null, [ref]\$errors)
            if (\$errors) { \$errors; exit 1 }"
    done
else
    echo 'PowerShell parser unavailable. Run on Windows with pwsh for native syntax validation.'
fi
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate linux/popcorn.desktop
fi
python3 -I - <<'PY'
import configparser
import hashlib
import json
from pathlib import Path
import plistlib
import subprocess
import tempfile
import xml.etree.ElementTree as ET

def check(ok, label):
    if not ok:
        raise SystemExit("Invalid packaging: " + label)

def config(path):
    data = configparser.ConfigParser(interpolation=None)
    data.optionxform = str
    with open(path) as f:
        data.read_file(f)
    return data

info = plistlib.loads(Path("macos/Info.plist").read_bytes())
agent = plistlib.loads(Path("macos/ai.popcorn.node.plist").read_bytes())
check(info["CFBundleIdentifier"] == "ai.popcorn.desktop" and info["LSUIElement"] is False
      and info["CFBundleExecutable"] == "popcorn-desktop"
      and info["CFBundleIconFile"] == "Popcorn"
      and info["NSBonjourServices"]
      and info["NSLocalNetworkUsageDescription"], "bundle metadata")
check(Path("macos/Popcorn.icns").read_bytes().startswith(b"icns"), "macOS icon")
check(Path("windows/popcorn.ico").read_bytes().startswith(b"\x00\x00\x01\x00"), "Windows icon")
check(agent["LimitLoadToSessionType"] == "Aqua" and agent["KeepAlive"] is True
      and agent["RunAtLoad"] is True and agent["Label"] == "ai.popcorn.node"
      and agent["ProgramArguments"] == ["/Applications/Popcorn.app/Contents/MacOS/popcorn-node"]
      and agent["EnvironmentVariables"]["POPCORN_SESSION_MODE"] == "graphical", "LaunchAgent")

ET.parse("linux/popcorn.svg")
wix = ET.parse("windows/popcorn.wxs")
ns = {"": "http://wixtoolset.org/schemas/v4/wxs"}
package = wix.find("Package", ns)
check(package.get("Scope") == "perUser" and package.find(".//ServiceInstall", ns) is None, "MSI scope")
check({e.get("Id") for e in package.findall(".//File", ns)} == {"DesktopExe","NodeExe","CliExe"}
      and package.find(".//Shortcut", ns).get("Directory") == "ProgramMenuFolder"
      and package.find(".//Shortcut", ns).get("Icon") == "PopcornIcon"
      and package.find(".//Icon[@Id='PopcornIcon']", ns) is not None, "MSI payload")
run = package.find(".//RegistryValue[@Name='PopcornNode']", ns)
check(run.get("Root") == "HKCU" and run.get("Value") == '"[#NodeExe]"'
      and run.get("Key") == r"Software\Microsoft\Windows\CurrentVersion\Run", "Run key")
check(package.get("UpgradeCode") == "05C50376-C470-4BAD-AD27-79896E7E364B"
      and package.get("Manufacturer") == "PetalNet", "MSI identity")
check(package.find("{http://wixtoolset.org/schemas/v4/wxs/ui}WixUI") is not None
      and {e.get("Id") for e in package.findall("WixVariable", ns)} >=
      {"WixUIBannerBmp", "WixUIDialogBmp", "WixUILicenseRtf"}, "MSI wizard")
check({e.get("Directory") for e in package.findall(".//Shortcut", ns)} ==
      {"ProgramMenuFolder", "DesktopFolder"} and all(
          e.find("ShortcutProperty[@Key='System.AppUserModel.ID']", ns).get("Value") == "PetalNet.Popcorn"
          for e in package.findall(".//Shortcut", ns)), "MSI shell identity")
check(package.find(".//Environment[@Name='PATH']", ns).get("System") == "no", "User PATH")
check({e.get("Path") for e in package.findall("{http://wixtoolset.org/schemas/v4/wxs/util}RestartResource")} >=
      {"[INSTALLFOLDER]" + exe + ".exe" for exe in ("popcorn-desktop", "popcorn-node", "llama-server")},
      "Restart Manager resources")
unit = config("linux/popcorn-node.service")
for section, key in [("Unit","PartOf"), ("Unit","After"), ("Install","WantedBy")]:
    check("graphical-session.target" in unit[section][key].split(), key)
service = unit["Service"]
check(service["Restart"] == "on-failure" and service["ExecStart"] == "/usr/bin/popcorn-node"
      and service["Environment"] == "POPCORN_SESSION_MODE=graphical", "user service")
entry = config("linux/popcorn.desktop")["Desktop Entry"]
check(entry["Type"] == "Application" and entry["Name"] == "Popcorn"
      and entry["Exec"] == "popcorn-desktop" and entry["Terminal"] == "false", "desktop entry")

# bash -n treats here-doc contents as data. Parse the installed scripts too.
for script, tag in [("deb","POST"), ("deb","PRE"), ("appimage","RUN")]:
    source = Path(f"linux/build-{script}.sh").read_text()
    body = source.split(f"<<'{tag}'\n", 1)[1].split(f"\n{tag}\n", 1)[0]
    subprocess.run(["sh", "-n"], input=body, text=True, check=True)

with tempfile.TemporaryDirectory(dir=".") as tmp:
    base = "https://example.org/v1"
    cmd = ["release/generate-manifest.sh", "1.2.3", base]
    files = []
    expected = []
    for name, os, arch in [("Popcorn-1.2.3-arm64.dmg","macos","aarch64"),
                           ("Popcorn-1.2.3-x64.msi","windows","x86_64"),
                           ("popcorn_1.2.3_amd64.deb","linux","x86_64"),
                           ("Popcorn-1.2.3-aarch64.AppImage","linux","aarch64")]:
        path = Path(tmp, name)
        data = name.encode()
        path.write_bytes(data)
        files.append(path)
        expected.append([os,arch,base+"/"+name,hashlib.sha256(data).hexdigest(),len(data)])
    first = subprocess.check_output(cmd + files)
    check(json.loads(first) == ["1.2.3", sorted(expected)], "release manifest")
    check(first == subprocess.check_output(cmd + files[::-1]), "manifest ordering")
    check(subprocess.run(cmd + files + files[:1], capture_output=True).returncode != 0, "duplicate targets")
    universal = Path(tmp, "Popcorn-1.2.3-universal.dmg")
    universal.write_bytes(b"both")
    _, rows = json.loads(subprocess.check_output(cmd + [universal]))
    check([row[:2] for row in rows] == [["macos","aarch64"],["macos","x86_64"]]
          and rows[0][2:] == rows[1][2:], "universal manifest")
    check(subprocess.run(cmd + [universal, files[0]], capture_output=True).returncode != 0,
          "universal and thin DMG collision")
print("Packaging validation passed")
PY
