"""Production browser appearance regression; synthetic IPC fixture only.
Use CHROMIUM_PATH and LANPEER_UI_QA_DIR as for ui-regression.py.
Tests preference persistence, independent motion, seeded geometry, standard mode,
density, real native setting command payloads, and appearance-only reset.
"""
import ast,json,os,pathlib,tempfile,threading,time
from http.server import ThreadingHTTPServer,SimpleHTTPRequestHandler
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
OUT=pathlib.Path(os.environ.get("LANPEER_UI_QA_DIR",tempfile.mkdtemp(prefix="lanpeer-appearance-qa-")))
OUT.mkdir(parents=True,exist_ok=True)
tree=ast.parse((ROOT/"scripts/ui-regression.py").read_text())
FIXTURE=next(ast.literal_eval(n.value) for n in tree.body if isinstance(n,ast.Assign) and any(isinstance(t,ast.Name) and t.id=="FIXTURE" for t in n.targets))
CSP=json.loads((ROOT/"app/src-tauri/tauri.conf.json").read_text())["app"]["security"]["csp"]
class Handler(SimpleHTTPRequestHandler):
    def __init__(self,*args,**kwargs):super().__init__(*args,directory=str(ROOT/"app/dist"),**kwargs)
    def end_headers(self):self.send_header("Content-Security-Policy",CSP);super().end_headers()
    def log_message(self,*_args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
threading.Thread(target=server.serve_forever,daemon=True).start()
BASE=f"http://127.0.0.1:{server.server_port}/"
def until(page,expression,arg=None):
    end=time.monotonic()+8
    while time.monotonic()<end:
        if page.evaluate(expression,arg):return
        page.wait_for_timeout(40)
    raise AssertionError(expression)
def root(page,key,value):until(page,"([k,v])=>document.documentElement.dataset[k]===v",[key,value])
def nav(page,name):page.get_by_role("navigation",name="主导航").filter(visible=True).get_by_role("button",name=name,exact=True).click()
def chat(page,name):
    page.get_by_role("button",name=name,exact=False).filter(visible=True).first.click()
    page.get_by_label("会话信息",exact=True).wait_for()
def back(page,mobile):
    if mobile:page.get_by_role("button",name="返回会话").click()
    else:page.locator("header.titlebar nav").get_by_role("button",name="聊天",exact=True).click()
def settings(page,mobile):
    if mobile and page.get_by_role("button",name="返回会话").is_visible():page.get_by_role("button",name="返回会话").click()
    nav(page,"设置")
    page.get_by_role("heading",name="设置",exact=True).wait_for()
def button(page,label):return page.get_by_role("button",name=label,exact=True)
def path(page):return page.locator(".unwind-stroke").get_attribute("d")
def row_bounds(page):
    row=page.locator(".conversation-item").first
    box=row.bounding_box();assert box
    return box["width"],box["height"]
def qa_page(browser,mobile=False):
    ctx=browser.new_context(viewport={"width":360 if mobile else 1152,"height":640 if mobile else 780},
        is_mobile=mobile,has_touch=mobile,color_scheme="light",
        user_agent="Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/130.0 Mobile Safari/537.36" if mobile else "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36")
    page=ctx.new_page();errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.add_init_script(FIXTURE+";if(!localStorage.getItem('lanpeer-appearance:v1'))localStorage.setItem('lanpeer-theme','dark');")
    page.goto(BASE)
    return ctx,page,errors
def desktop(browser):
    ctx,page,errors=qa_page(browser)
    root(page,"theme","dark");root(page,"interfaceStyle","ink");root(page,"inkVariation","on")
    # Legacy theme migration is independent of style and animation.
    settings(page,False);button(page,"浅色").click();root(page,"theme","light")
    button(page,"无动画").click();root(page,"motion","limited")
    assert page.get_by_role("switch",name="随机线条变化").is_checked()
    nav(page,"聊天");chat(page,"我的手机")
    first=path(page);assert first
    page.wait_for_timeout(1350);assert path(page)==first,"Polling must not reseed"
    chat(page,"工作电脑");chat(page,"我的手机")
    varied=path(page);assert first!=varied,"Explicit re-selection should vary when enabled even with animations off"
    page.screenshot(path=str(OUT/"appearance-ink-chat.png"),animations="disabled")
    settings(page,False);page.get_by_role("switch",name="随机线条变化").uncheck();root(page,"inkVariation","off")
    root(page,"motion","limited")
    nav(page,"聊天");chat(page,"我的手机");fixed=path(page)
    chat(page,"工作电脑");chat(page,"我的手机");assert path(page)==fixed,"Fixed contour must return to the same geometry"
    normal=row_bounds(page)
    # Rounded mode uses actual rounded surfaces, no handdrawn line/selection path.
    settings(page,False);button(page,"标准圆角").click();root(page,"interfaceStyle","rounded")
    root(page,"inkVariation","off");root(page,"motion","limited");root(page,"density","comfortable")
    page.get_by_role("switch",name="随机线条变化").check();root(page,"inkVariation","on")
    # The random toggle is independent of standard style and remains persisted for ink.
    nav(page,"聊天");chat(page,"我的手机")
    assert page.locator(".regular-selection-frame").count()==1
    assert page.locator(".unwind-stroke").count()==0
    assert page.locator(".material-nav-stroke").count()==0
    assert page.locator(".standard-nav-track").count()>=1
    bubble=page.locator(".bubble").first
    assert bubble.evaluate("(e)=>getComputedStyle(e).borderTopLeftRadius")=="16px"
    assert page.locator(".bubble .ink-outline").count()==0
    assert row_bounds(page)==normal,"Style switch may not alter chat hitboxes"
    button(page,"添加附件").click();page.locator(".attachment-tray").wait_for()
    assert page.locator(".attachment-tray").evaluate("(e)=>getComputedStyle(e).borderTopLeftRadius")=="18px"
    button(page,"关闭附件菜单").click()
    page.get_by_role("button",name="消息操作").first.click()
    dlg=page.get_by_role("dialog");dlg.wait_for();assert dlg.evaluate("(e)=>getComputedStyle(e).borderTopLeftRadius")=="18px"
    button(page,"关闭").click()
    page.get_by_role("textbox",name="输入消息").fill("外观重置不丢失草稿")
    page.screenshot(path=str(OUT/"appearance-rounded-chat.png"),animations="disabled")
    nav(page,"传输")
    assert page.locator(".sketch-progress .progress-track-line").first.get_attribute("d")=="M3 7 H197"
    assert page.get_by_role("progressbar").count()>0
    nav(page,"设备");button(page,"连接设备").click();page.get_by_role("dialog").wait_for()
    assert page.get_by_role("dialog").evaluate("(e)=>getComputedStyle(e).borderTopLeftRadius")=="18px"
    button(page,"关闭").click()
    settings(page,False);button(page,"紧凑").click();root(page,"density","compact");button(page,"深色").click();root(page,"theme","dark")
    page.screenshot(path=str(OUT/"appearance-settings-desktop.png"),animations="disabled")
    nav(page,"聊天");assert row_bounds(page)[1]<normal[1] and row_bounds(page)[1]>=60
    # Every preference persists across reload.
    page.reload();root(page,"interfaceStyle","rounded");root(page,"inkVariation","on");root(page,"density","compact");root(page,"theme","dark");root(page,"motion","limited")
    settings(page,False)
    # Actual transfer settings are saved through existing backend command; no fake local toggle.
    page.get_by_label("自动接收可信设备的文件").uncheck()
    page.get_by_label("单个接收文件最大大小（GiB）").fill("4")
    button(page,"保存传输设置").click()
    until(page,"()=>window.__qaCalls.some(([c,a])=>c==='save_settings'&&a.settings.autoReceive===false&&a.settings.maxReceiveBytes===4294967296)")
    calls=page.evaluate("window.__qaCalls.filter(([c])=>c==='save_settings').length")
    page.evaluate("localStorage.setItem('lanpeer.avatar.v1:'+('a'.repeat(64)),'avatar-sentinel')")
    # Reset only appearance, not avatar or real transfer settings.
    button(page,"恢复外观默认值").click()
    root(page,"theme","light");root(page,"interfaceStyle","ink");root(page,"density","comfortable")
    assert page.get_by_role("switch",name="随机线条变化").is_checked()
    assert button(page,"自动").get_attribute("aria-pressed")=="true"
    assert page.evaluate("localStorage.getItem('lanpeer.avatar.v1:'+('a'.repeat(64)))")=="avatar-sentinel"
    assert page.evaluate("window.__qaCalls.filter(([c])=>c==='save_settings').length")==calls
    assert not page.get_by_label("自动接收可信设备的文件").is_checked()
    assert page.get_by_label("单个接收文件最大大小（GiB）").input_value()=="4"
    # System theme responds live without rewriting user preference.
    page.emulate_media(color_scheme="dark");root(page,"theme","dark")
    assert button(page,"跟随系统").get_attribute("aria-pressed")=="true"
    assert not errors,errors
    ctx.close()
def mobile(browser):
    ctx,page,errors=qa_page(browser,True)
    settings(page,True)
    button(page,"标准圆角").tap();button(page,"紧凑").tap();button(page,"浅色").tap();button(page,"无动画").tap()
    root(page,"interfaceStyle","rounded");root(page,"density","compact");root(page,"motion","limited")
    page.get_by_role("group",name="界面风格").scroll_into_view_if_needed()
    page.screenshot(path=str(OUT/"appearance-settings-mobile.png"),animations="disabled")
    assert page.evaluate("document.documentElement.scrollWidth===innerWidth")
    nav(page,"聊天");chat(page,"我的手机")
    assert page.locator(".bubble").first.evaluate("(e)=>getComputedStyle(e).borderTopLeftRadius")=="16px"
    page.get_by_role("textbox",name="输入消息").fill("移动端圆角测试")
    page.set_viewport_size({"width":360,"height":340})
    button(page,"发送消息").wait_for()
    box=button(page,"发送消息").bounding_box();assert box and box["y"]+box["height"]<=342
    page.screenshot(path=str(OUT/"appearance-mobile-keyboard.png"),animations="disabled")
    button(page,"发送消息").tap()
    until(page,"()=>window.__qaCalls.some(([c,a])=>c==='send_text'&&a.text==='移动端圆角测试')")
    assert not page.locator(".ink-flight").count()
    page.set_viewport_size({"width":360,"height":640})
    page.screenshot(path=str(OUT/"appearance-rounded-mobile.png"),animations="disabled")
    assert not errors,errors
    ctx.close()
try:
    with sync_playwright() as p:
        launch={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--single-process","--no-zygote","--disable-gpu"]}
        if os.getenv("CHROMIUM_PATH"):launch["executable_path"]=os.environ["CHROMIUM_PATH"]
        for run in (desktop,mobile):
            b=p.chromium.launch(**launch);run(b);b.close()
    print("Appearance regression passed: migrated theme, interaction-only variation/fixed geometry, independent motion and rounded surfaces, density, persistence and safe reset, native transfer payload, desktop/mobile/IME")
finally:server.shutdown()
