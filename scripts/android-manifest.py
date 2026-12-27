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
# Support system launchers which prefer a dedicated round adaptive icon.
application = root.find("application")
if application is None:
    raise RuntimeError("Android manifest application element missing")
application.set(f"{{{ns}}}icon", "@mipmap/ic_launcher")
application.set(f"{{{ns}}}roundIcon", "@mipmap/ic_launcher_round")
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

# Generate pinned Tauri CLI adaptive icons from the approved vector. Android
# launcher masks use a separate porcelain background and centered foreground.
import subprocess
import tempfile
with tempfile.TemporaryDirectory(prefix="lanpeer-icons-") as tmp:
    subprocess.run(["npm", "run", "tauri", "--", "icon",
                    "src-tauri/icons/icon-manifest.json", "-o", str(Path(tmp).resolve())],
                   cwd="app", check=True)
    from shutil import copytree
    resources = path.parent / "res"
    copytree(Path(tmp) / "android", resources, dirs_exist_ok=True)
    adaptive = resources / "mipmap-anydpi-v26/ic_launcher.xml"
    if not adaptive.exists():
        raise RuntimeError("generated adaptive launcher icon absent")
    copyfile(adaptive, adaptive.with_name("ic_launcher_round.xml"))
    print("Installed LanPeer A adaptive, monochrome, and legacy launcher icons")

# Android Wi-Fi multicast filtering can suppress raw mDNS even in foreground.
# Use the existing normal CHANGE_WIFI_MULTICAST_STATE permission only while an
# Activity is visible. Do not acquire a CPU/wake lock or background service.
# https://developer.android.com/reference/android/net/wifi/WifiManager.MulticastLock
activity_path = package / "MainActivity.kt"
activity_source = activity_path.read_text()
marker = "// LanPeer foreground discovery multicast lock"
if marker not in activity_source:
    if re.search(r"override\s+fun\s+on(?:Start|Stop)\s*\(", activity_source):
        raise RuntimeError("Generated MainActivity lifecycle changed; integrate discovery lock explicitly")
    lifecycle = '''
    // LanPeer foreground discovery multicast lock
    private var lanPeerDiscoveryLock: android.net.wifi.WifiManager.MulticastLock? = null

    override fun onStart() {
        super.onStart()
        try {
            if (lanPeerDiscoveryLock?.isHeld != true) {
                val wifi = applicationContext.getSystemService(android.content.Context.WIFI_SERVICE)
                    as? android.net.wifi.WifiManager
                lanPeerDiscoveryLock = wifi?.createMulticastLock("lanpeer:foreground-discovery")?.apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }
        } catch (_: Exception) {
            // UDP discovery/manual numeric address remain available.
            lanPeerDiscoveryLock = null
        }
    }

    override fun onStop() {
        try {
            lanPeerDiscoveryLock?.let { if (it.isHeld) it.release() }
        } catch (_: Exception) {
            // Activity/process teardown must not depend on Wi-Fi driver state.
        } finally {
            lanPeerDiscoveryLock = null
            super.onStop()
        }
    }
'''
    updated, count = re.subn(r"(class\s+MainActivity\s*:\s*TauriActivity\(\)\s*\{)",
                             lambda match: match.group(1) + lifecycle, activity_source, count=1)
    if count != 1:
        raise RuntimeError("Generated MainActivity shape changed; unable to add foreground lock")
    activity_path.write_text(updated)
    print("Android visible Activity holds/release multicast discovery lock")
