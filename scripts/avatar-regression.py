"""Exercise actual production avatar settings in a browser, with synthetic IPC only.
Usage: cd app && npm run build; cd ..; CHROMIUM_PATH=<path> python scripts/avatar-regression.py
Uses only generated test images; no participant photos or real native device are accessed.
"""
import ast
import base64
import io
import json
import os
import pathlib
import tempfile
import threading
from http.server import ThreadingHTTPServer, SimpleHTTPRequestHandler
from PIL import Image, ImageDraw
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = pathlib.Path(os.environ.get("LANPEER_UI_QA_DIR", tempfile.mkdtemp(prefix="lanpeer-avatar-qa-")))
OUT.mkdir(parents=True, exist_ok=True)
source = ast.parse((ROOT / "scripts" / "ui-regression.py").read_text())
FIXTURE = next(ast.literal_eval(node.value) for node in source.body if isinstance(node, ast.Assign)
               and any(isinstance(target, ast.Name) and target.id == "FIXTURE" for target in node.targets))
CSP = json.loads((ROOT / "app/src-tauri/tauri.conf.json").read_text())["app"]["security"]["csp"]

class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(ROOT / "app/dist"), **kwargs)
    def end_headers(self):
        self.send_header("Content-Security-Policy", CSP)
        super().end_headers()
    def log_message(self, *_args):
        pass

server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
thread = threading.Thread(target=server.serve_forever, daemon=True)
thread.start()
BASE = f"http://127.0.0.1:{server.server_port}/"

def input_image():
    img = Image.new("RGBA", (480, 320))
    d = ImageDraw.Draw(img)
    d.rectangle((0, 0, 159, 319), fill=(230, 64, 72, 255))
    d.rectangle((160, 0, 319, 319), fill=(39, 188, 101, 255))
    d.rectangle((320, 0, 479, 159), fill=(37, 100, 224, 0))
    d.rectangle((320, 160, 479, 319), fill=(37, 100, 224, 255))
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return {"name": "generated-rgba.png", "mimeType": "image/png", "buffer": buf.getvalue()}

def landscape():
    # Synthetic color image, not an external asset: natural-looking sky/mountains/lake.
    img = Image.new("RGB", (384, 320), (111, 197, 231))
    d = ImageDraw.Draw(img)
    d.ellipse((248, 22, 307, 81), fill=(255, 223, 127))
    d.polygon([(0,210),(110,40),(220,209),(280,81),(384,209)], fill=(84,105,134))
    d.polygon([(70,102),(110,40),(151,104),(116,83),(99,107)], fill=(235,239,244))
    d.rectangle((0,210,384,319),fill=(41,149,166))
    d.polygon([(0,259),(62,225),(105,266),(203,231),(295,263),(384,230),(384,320),(0,320)],fill=(46,103,104))
    buf=io.BytesIO()
    img.save(buf,"PNG")
    return {"name":"generated-landscape.png","mimeType":"image/png","buffer":buf.getvalue()}

def stored(page, key):
    value = page.evaluate("(id)=>localStorage.getItem('lanpeer.avatar.v1:'+id)", key)
    if not value:
        return None
    assert value.startswith("data:image/png;base64,")
    assert len(value) <= 400 * 1024
    return Image.open(io.BytesIO(base64.b64decode(value.split(",", 1)[1]))).convert("RGBA")

def nav(page, name):
    page.get_by_role("navigation", name="主导航").get_by_role("button", name=name, exact=True).filter(visible=True).click()

def own_editor(page):
    nav(page, "设置")
    page.get_by_role("button", name="更换头像").click()
    page.get_by_role("dialog", name="设置我的头像").wait_for()
    assert page.get_by_text("仅本机显示，不改变设备身份", exact=False).count() == 1

def choose(page, file):
    page.get_by_label("选择头像图片文件").set_input_files(file)

def peer_editor(page):
    page.get_by_role("button", name="我的手机", exact=False).first.click()
    page.get_by_role("button", name="会话信息", exact=True).click()
    page.get_by_role("button", name="自定义本地头像").click()
    page.get_by_role("dialog", name="设置本机显示头像").wait_for()

def test_mobile(browser):
    ctx=browser.new_context(viewport={"width":360,"height":640},is_mobile=True,has_touch=True,
                            user_agent="Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/130.0 Mobile Safari/537.36")
    page=ctx.new_page()
    errors=[]
    page.on("pageerror",lambda err:errors.append(str(err)))
    page.add_init_script(FIXTURE)
    page.goto(BASE)
    own_editor(page)
    # Reject active SVG masquerading as PNG, and retain previous state.
    choose(page,{"name":"bad.png","mimeType":"image/png","buffer":b"<svg xmlns='http://www.w3.org/2000/svg'/>"})
    page.get_by_role("alert").filter(has_text="不支持 SVG").wait_for()
    assert stored(page,"a"*64) is None
    choose(page,input_image())
    page.get_by_role("img",name="圆形头像裁切预览，可拖动图片").wait_for()
    zoom=page.get_by_role("slider",name="头像缩放")
    zoom.fill("1.5")
    page.get_by_role("slider",name="头像左右位置").fill("1")
    page.get_by_role("slider",name="头像上下位置").fill("0")
    page.screenshot(path=str(OUT/"avatar-mobile-crop.png"),animations="disabled")
    page.set_viewport_size({"width":360,"height":340})
    page.get_by_role("button",name="保存头像").wait_for(state="visible")
    bounds=page.get_by_role("button",name="保存头像").bounding_box()
    assert bounds and bounds["y"]+bounds["height"]<=342,"Footer must remain usable with reduced keyboard viewport"
    page.screenshot(path=str(OUT/"avatar-mobile-keyboard.png"),animations="disabled")
    page.get_by_role("button",name="保存头像").click()
    own=stored(page,"a"*64)
    assert own and own.size==(256,256)
    # Right-aligned 1.5x crop samples the blue area, preserving actual colors and alpha.
    assert own.getpixel((210,215))==(37,100,224,255),own.getpixel((210,215))
    assert own.getpixel((210,30))[3]==0,own.getpixel((210,30))
    assert page.locator(".profile-avatar-setting .lp-avatar-custom img").count()==1
    page.set_viewport_size({"width":360,"height":640})
    nav(page,"聊天")
    peer_editor(page)
    choose(page,landscape())
    preview=page.get_by_role("img",name="圆形头像裁切预览，可拖动图片")
    preview.wait_for()
    # Verify pointer drag changes source position without altering hitbox.
    box=preview.bounding_box()
    assert box
    before=float(page.get_by_role("slider",name="头像左右位置").input_value())
    page.mouse.move(box["x"]+box["width"]/2,box["y"]+box["height"]/2)
    page.mouse.down()
    page.mouse.move(box["x"]+box["width"]/2+24,box["y"]+box["height"]/2,steps=4)
    page.mouse.up()
    after=float(page.get_by_role("slider",name="头像左右位置").input_value())
    assert before!=after,"Drag must reposition crop"
    page.get_by_role("button",name="保存头像").click()
    peer=stored(page,"b"*64)
    assert peer and peer.size==(256,256)
    assert stored(page,"a"*64).tobytes()==own.tobytes()
    assert page.locator(".chat-person .lp-avatar-custom img").count()==1
    page.get_by_role("button",name="返回会话").click()
    row=page.get_by_role("button",name="我的手机",exact=False).first
    assert row.locator(".lp-avatar-custom img").count()==1
    assert row.locator(".presence-dot").count()==1,"Status dot is independent of avatar"
    page.screenshot(path=str(OUT/"avatar-mobile-list.png"),animations="disabled")
    # Reload the production entry point and confirm both preferences remain.
    page.reload()
    page.get_by_role("button",name="我的手机",exact=False).first.wait_for()
    assert page.get_by_role("button",name="我的手机",exact=False).first.locator(".lp-avatar-custom img").count()==1
    assert stored(page,"a"*64).tobytes()==own.tobytes()
    peer_editor(page)
    page.get_by_role("button",name="恢复默认").click()
    page.get_by_role("button",name="取消",exact=True).click()
    assert stored(page,"b"*64) is not None,"Cancel must not clear the persisted crop"
    page.get_by_role("button",name="会话信息",exact=True).click()
    page.get_by_role("button",name="自定义本地头像").click()
    page.get_by_role("button",name="恢复默认").click()
    page.get_by_role("button",name="保存头像").click()
    assert stored(page,"b"*64) is None and stored(page,"a"*64) is not None
    assert page.locator(".chat-person .lp-avatar-default svg").count()==1
    assert not page.evaluate("window.__qaCalls.some(x=>['send_text','send_file','save_settings','confirm_pair'].includes(x[0]))")
    assert not errors,errors
    ctx.close()

def test_desktop(browser):
    ctx=browser.new_context(viewport={"width":1152,"height":780},reduced_motion="reduce")
    page=ctx.new_page()
    page.add_init_script(FIXTURE)
    page.goto(BASE)
    own_editor(page)
    choose(page,landscape())
    page.get_by_role("img",name="圆形头像裁切预览，可拖动图片").wait_for()
    page.keyboard.press("Tab")
    page.screenshot(path=str(OUT/"avatar-desktop-editor.png"),animations="disabled")
    page.get_by_role("button",name="保存头像").click()
    assert stored(page,"a"*64)
    ctx.close()

try:
    with sync_playwright() as p:
        browser=p.chromium.launch(headless=True,executable_path=os.environ.get("CHROMIUM_PATH") or None,
                                  args=["--no-sandbox","--disable-dev-shm-usage"])
        test_mobile(browser)
        test_desktop(browser)
        browser.close()
    print("Avatar regression passed: 360x640 + reduced viewport, desktop, CSP, file validation, crop/drag/alpha/color, local persistence, cancel/reset, no identity IPC")
finally:
    server.shutdown()
