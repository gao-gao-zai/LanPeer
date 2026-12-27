"""Production-window chrome front-end regression, using synthetic Tauri IPC.
This verifies drag routing, button controls, native state synchronization and CSS.
It does not exercise real Win32/DWM, physical mouse drag, monitor DPI or snap.
Run: npm run build under app; CHROMIUM_PATH=<browser> python scripts/window-regression.py
"""
import ast
import json
import os
import pathlib
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer, SimpleHTTPRequestHandler
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = pathlib.Path(os.environ.get("LANPEER_UI_QA_DIR", tempfile.mkdtemp(prefix="lanpeer-window-qa-")))
OUT.mkdir(parents=True, exist_ok=True)
source = ast.parse((ROOT / "scripts" / "ui-regression.py").read_text())
FIXTURE = next(ast.literal_eval(node.value) for node in source.body if isinstance(node, ast.Assign)
               and any(isinstance(target, ast.Name) and target.id == "FIXTURE" for target in node.targets))
WINDOW_FIXTURE = r"""
(() => {
 const api=window.__TAURI_INTERNALS__, previous=api.invoke, callbacks=new Map(), events=new Map();
 let nextId=100, maximized=false;
 api.transformCallback=(fn)=>{const id=++nextId;callbacks.set(id,fn);return id};
 api.unregisterCallback=(id)=>callbacks.delete(id);
 window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener=(event,id)=>{if(events.has(id)){callbacks.delete(events.get(id).handler);events.delete(id)}};
 api.invoke=async(cmd,args={})=>{
   const result=await previous(cmd,args);
   if(cmd==='plugin:event|listen'){const id=++nextId;events.set(id,args);return id}
   if(cmd==='plugin:event|unlisten'){window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(args.event,args.eventId);return null}
   if(cmd==='plugin:window|is_maximized')return maximized;
   if(cmd==='plugin:window|toggle_maximize'){maximized=!maximized;return null}
   return result;
 };
 window.__qaWindow={events:()=>Array.from(events.values()).map(x=>x.event),
   external:(state,event='tauri://resize')=>{
     maximized=state;
     for(const e of events.values())if(e.event===event){
       const payload=event==='tauri://scale-change'?{scaleFactor:1.5,size:{width:1200,height:800}}:{width:1200,height:800};
       callbacks.get(e.handler)?.({event,payload,id:e.handler});
     }
   }};
})();
"""
CSP = json.loads((ROOT / "app/src-tauri/tauri.conf.json").read_text())["app"]["security"]["csp"]
class Handler(SimpleHTTPRequestHandler):
    def __init__(self,*args,**kwargs):
        super().__init__(*args,directory=str(ROOT/"app/dist"),**kwargs)
    def end_headers(self):
        self.send_header("Content-Security-Policy",CSP)
        super().end_headers()
    def log_message(self,*_args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
threading.Thread(target=server.serve_forever,daemon=True).start()
BASE=f"http://127.0.0.1:{server.server_port}/"

def wait_for(page,expression,arg=None):
    end=time.monotonic()+8
    while time.monotonic()<end:
        if page.evaluate(expression,arg):return
        page.wait_for_timeout(40)
    raise AssertionError("Timed out: "+expression)

def command_count(page,name):
    return page.evaluate("(name)=>window.__qaCalls.filter(([cmd])=>cmd==='plugin:window|'+name).length",name)

def assert_square_client(page):
    geometry=page.locator(".desktop-platform.app-shell").evaluate(
      "(e)=>({r:getComputedStyle(e).borderTopLeftRadius,b:getComputedStyle(e).borderTopWidth,w:e.getBoundingClientRect().width,h:e.getBoundingClientRect().height,vw:innerWidth,vh:innerHeight})")
    assert geometry["r"]=="0px" and geometry["b"]=="0px",geometry
    assert abs(geometry["w"]-geometry["vw"])<=1 and abs(geometry["h"]-geometry["vh"])<=1,geometry

def fire_mouse(page,selector,detail,button=0,buttons=1):
    page.locator(selector).first.dispatch_event("mousedown",{"button":button,"buttons":buttons,"detail":detail,"bubbles":True,"cancelable":True})

def test_desktop(browser):
    context=browser.new_context(viewport={"width":1152,"height":780},reduced_motion="reduce")
    page=context.new_page()
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.add_init_script(FIXTURE+";"+WINDOW_FIXTURE)
    page.goto(BASE)
    wait_for(page,"document.documentElement.dataset.windowMaximized==='false'")
    wait_for(page,"window.__qaWindow.events().filter(x=>x==='tauri://resize').length===1")
    assert_square_client(page)
    assert page.locator("[data-tauri-drag-region]").count()==0,"Avoid duplicate built-in plus delegated drag"
    before=command_count(page,"start_dragging")
    # SVG path, title text and blank spacers all delegate to one native drag command.
    for selector in (".brand svg path",".brand strong",".title-drag"):
        fire_mouse(page,selector,1)
    wait_for(page,"(before)=>window.__qaCalls.filter(([c])=>c==='plugin:window|start_dragging').length===before+3",arg=before)
    # Nav, caption controls, right-click and nonprimary/chorded input must not drag.
    for selector in (".titlebar nav button",".window-controls button"):
        fire_mouse(page,selector,1)
    fire_mouse(page,".brand strong",1,button=2,buttons=2)
    fire_mouse(page,".brand strong",1,button=0,buttons=3)
    assert command_count(page,"start_dragging")==before+3
    toggle_before=command_count(page,"toggle_maximize")
    fire_mouse(page,".brand svg path",2)
    wait_for(page,"document.documentElement.dataset.windowMaximized==='true'")
    assert command_count(page,"toggle_maximize")==toggle_before+1
    assert command_count(page,"start_dragging")==before+3
    assert_square_client(page)
    page.get_by_role("button",name="最大化 / 还原",exact=True).click()
    wait_for(page,"document.documentElement.dataset.windowMaximized==='false'")
    page.get_by_role("button",name="最小化",exact=True).click()
    page.get_by_role("button",name="关闭窗口",exact=True).click()
    assert command_count(page,"minimize")==1 and command_count(page,"close")==1
    # Model an OS maximize, monitor scale change, and burst of resize events.
    page.evaluate("window.__qaWindow.external(true)")
    wait_for(page,"document.documentElement.dataset.windowMaximized==='true'")
    page.evaluate("window.__qaWindow.external(false,'tauri://scale-change')")
    wait_for(page,"document.documentElement.dataset.windowMaximized==='false'")
    queries=command_count(page,"is_maximized")
    page.evaluate("for(let i=0;i<40;i++)window.__qaWindow.external(i%2===1)")
    wait_for(page,"document.documentElement.dataset.windowMaximized==='true'")
    assert command_count(page,"is_maximized")<=queries+2,"Resize burst must coalesce native IPC"
    for width,height in ((900,680),(380,500),(1152,780)):
        page.set_viewport_size({"width":width,"height":height})
        page.wait_for_timeout(100)
        assert_square_client(page)
        assert page.get_by_role("button",name="关闭窗口",exact=True).is_visible()
    page.screenshot(path=str(OUT/"window-chrome-desktop.png"),animations="disabled")
    page.set_viewport_size({"width":380,"height":500})
    page.screenshot(path=str(OUT/"window-chrome-compact.png"),animations="disabled")
    assert not errors,errors
    context.close()

def test_mobile(browser):
    ctx=browser.new_context(viewport={"width":390,"height":844},is_mobile=True,has_touch=True,
      user_agent="Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/130.0 Mobile Safari/537.36")
    page=ctx.new_page()
    page.add_init_script(FIXTURE+";"+WINDOW_FIXTURE)
    page.goto(BASE)
    page.wait_for_timeout(280)
    assert page.locator(".desktop-platform").count()==0
    assert page.locator(".window-controls").count()==0
    assert not page.evaluate("window.__qaCalls.some(([c])=>c.startsWith('plugin:window|'))")
    ctx.close()

try:
    conf=json.loads((ROOT/"app/src-tauri/tauri.windows.conf.json").read_text())["app"]["windows"][0]
    assert conf["shadow"] and conf["resizable"] and not conf["decorations"] and not conf.get("transparent",False)
    permissions=json.loads((ROOT/"app/src-tauri/capabilities/default.json").read_text())["permissions"]
    assert {"core:window:allow-start-dragging","core:window:allow-is-maximized","core:window:allow-toggle-maximize"}<=set(permissions)
    with sync_playwright() as p:
        launch={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--single-process","--no-zygote","--disable-gpu"]}
        if os.getenv("CHROMIUM_PATH"):launch["executable_path"]=os.environ["CHROMIUM_PATH"]
        browser=p.chromium.launch(**launch)
        test_desktop(browser)
        browser.close()
        browser=p.chromium.launch(**launch)
        test_mobile(browser)
        browser.close()
    print("Window regression passed: drag target routing, double-click, caption actions, maximize/restore, external resize/DPI event simulation, native border=0, compact controls, Android excluded")
finally:
    server.shutdown()
