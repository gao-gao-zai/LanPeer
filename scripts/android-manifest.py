"""Patch generated Android app after tauri android init; keep LAN target compatibility explicit."""
from pathlib import Path
import xml.etree.ElementTree as ET
import re
path = Path("app/src-tauri/gen/android/app/src/main/AndroidManifest.xml")
ns = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ns)
tools_ns = "http://schemas.android.com/tools"
ET.register_namespace("tools", tools_ns)
tree = ET.parse(path)
root = tree.getroot()
# Android 17 enforces broad LAN runtime permission at target >=37.
# Our LAN protocol needs persistent direct UDP/TCP and has not implemented the
# target-37 permission/rationale/denial UX; Android's official legacy SDK <=36
# compatibility path retains INTERNET-based access. Do not add/request the new
# permission at this target. Suppress template/dependency manifest contributions.
local_network = "android.permission.ACCESS_LOCAL_NETWORK"
for entry in list(root.findall("uses-permission")):
    if entry.get(f"{{{ns}}}name") == local_network:
        root.remove(entry)
root.insert(0, ET.Element("uses-permission", {
    f"{{{ns}}}name": local_network, f"{{{tools_ns}}}node": "remove"
}))
known = {e.get(f"{{{ns}}}name") for e in root.findall("uses-permission")}
for permission in ("INTERNET", "ACCESS_NETWORK_STATE", "ACCESS_WIFI_STATE", "CHANGE_WIFI_MULTICAST_STATE"):
    name = f"android.permission.{permission}"
    if name not in known:
        root.insert(0, ET.Element("uses-permission", {f"{{{ns}}}name": name}))
# Keep the chat composer above the Android IME (no overlay or extra permission).
for activity in root.findall("./application/activity"):
    if activity.get(f"{{{ns}}}name", "").endswith("MainActivity"):
        activity.set(f"{{{ns}}}windowSoftInputMode", "adjustResize")
tree.write(path, encoding="utf-8", xml_declaration=True)

# Tauri 2.13 template generates targetSdk = 37. Preserve modern compileSdk, but
# make the intended target explicit on every fresh generated project.
# AndroidManifest.xml lives app/src/main; parents[2] is app.
gradle = path.parents[2] / "build.gradle.kts"
original = gradle.read_text()
updated, count = re.subn(r"(?m)^(\s*targetSdk\s*=\s*)\d+(?=\s*(?://[^\n]*)?$)", r"\g<1>36", original)
if count != 1:
    raise RuntimeError(f"Expected one generated application targetSdk assignment, found {count}: {gradle}")
gradle.write_text(updated)
print("Pinned Android application targetSdk = 36 (compileSdk unchanged)")

# Preserve native adapter in the generated Android Gradle source tree.
from shutil import copyfile
source = Path("app/src-tauri/android/LanPeerDocumentsPlugin.kt")
package = path.parent / "java/com/gaozai/lanpeer"
package.mkdir(parents=True, exist_ok=True)
copyfile(source, package / source.name)
