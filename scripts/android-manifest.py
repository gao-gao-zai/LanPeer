"""Patch only the generated Android manifest after tauri android init."""
from pathlib import Path
import xml.etree.ElementTree as ET
path = Path("app/src-tauri/gen/android/app/src/main/AndroidManifest.xml")
ns = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ns)
tree = ET.parse(path)
root = tree.getroot()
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

# Preserve native adapter in the generated Android Gradle source tree.
from shutil import copyfile
source = Path("app/src-tauri/android/LanPeerDocumentsPlugin.kt")
package = path.parent / "java/com/gaozai/lanpeer"
package.mkdir(parents=True, exist_ok=True)
copyfile(source, package / source.name)
