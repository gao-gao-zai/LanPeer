"""Run motion invariants and rAF cadence on the actual production bundles.
Optional LANPEER_BASELINE_DIST points to a pinned previous Vite build.
Headless Chromium measurements are not native Android/Windows FPS claims.
"""
import json, os, pathlib, statistics, subprocess, tempfile, time
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
OUT=pathlib.Path(os.environ.get('LANPEER_MOTION_QA_DIR',tempfile.mkdtemp(prefix='lanpeer-motion-')))
OUT.mkdir(parents=True,exist_ok=True)
fixture=(ROOT/'scripts/ui-regression.py').read_text().split('FIXTURE=r"""')[1].split('"""')[0]
INSTRUMENT="""(()=>{window.__scenes=0;window.__sceneFailures=0;window.__raf=[];window.__sampling=false;window.__sceneSupported=typeof document.startViewTransition==='function';if(window.__sceneSupported){const start=document.startViewTransition.bind(document);document.startViewTransition=(cb)=>{window.__scenes++;const tx=start(cb);tx.ready.catch(()=>window.__sceneFailures++);return tx}};function ticker(t){if(window.__sampling)window.__raf.push(t);requestAnimationFrame(ticker)}requestAnimationFrame(ticker)})()"""
servers=[]
def serve(directory,port):
    p=subprocess.Popen(['python','-m','http.server',str(port),'--bind','127.0.0.1','--directory',str(directory)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);servers.append(p);return f'http://127.0.0.1:{port}/'
def sample(page,action):
    page.evaluate('window.__raf=[];window.__sampling=true')
    action()
    page.wait_for_timeout(380)
    stamps=page.evaluate('window.__sampling=false;window.__raf')
    intervals=[b-a for a,b in zip(stamps,stamps[1:])]
    if not intervals:return {'frames':0}
    return {'frames':len(intervals),'median_ms':round(statistics.median(intervals),2),'p95_ms':round(sorted(intervals)[min(len(intervals)-1,int(.95*len(intervals)))],2),'max_ms':round(max(intervals),2),'over_25ms':sum(x>25 for x in intervals),'observed_fps':round(1000/(sum(intervals)/len(intervals)),1)}
def direct_sample(page,selector):
    # Click and gather rAF timestamps inside the page, no Playwright actionability
    # delay in the measured window. This measures main-thread frame cadence.
    stamps=page.evaluate("""selector=>new Promise(resolve=>{const el=document.querySelector(selector);if(!el)throw new Error('missing '+selector);const t0=performance.now(),samples=[t0];el.click();function frame(t){samples.push(t);if(t-t0>=350)resolve(samples);else requestAnimationFrame(frame)}requestAnimationFrame(frame)})""",selector)
    intervals=[b-a for a,b in zip(stamps,stamps[1:]) if b>=a]
    return {'frames':len(intervals),'median_ms':round(statistics.median(intervals),2),'p95_ms':round(sorted(intervals)[min(len(intervals)-1,int(.95*len(intervals)))],2),'max_ms':round(max(intervals),2),'over_25ms':sum(x>25 for x in intervals),'observed_fps':round(1000/(sum(intervals)/len(intervals)),1)}
def run(browser,url,label,mobile,current,cpu=1,reduced=False,legacy=False,low=False):
    viewport={'width':390,'height':844} if mobile else {'width':1152,'height':780}
    ctx=browser.new_context(viewport=viewport,is_mobile=mobile,has_touch=mobile,reduced_motion='reduce' if reduced else 'no-preference',user_agent='Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/140.0 Mobile Safari/537.36' if mobile else None)
    p=ctx.new_page();errs=[];p.on('pageerror',lambda e:errs.append(str(e)))
    p.add_init_script(fixture);p.add_init_script(INSTRUMENT)
    if low:p.add_init_script("Object.defineProperty(navigator,'hardwareConcurrency',{get:()=>2})")
    if legacy:p.add_init_script("Object.defineProperty(document,'startViewTransition',{value:undefined,configurable:true})")
    if cpu>1:
        cdp=ctx.new_cdp_session(p);cdp.send('Emulation.setCPUThrottlingRate',{'rate':cpu})
    p.goto(url);p.get_by_role('button',name='我的手机',exact=False).first.wait_for();p.wait_for_timeout(200)
    select=lambda name:p.get_by_role('button',name=name,exact=False).first.click()
    if current and mobile:
        p.evaluate("""()=>{window.__panel=document.querySelector('.chat-content');window.__panelFrames=[];window.__watchPanel=true;const tick=()=>{if(!window.__watchPanel)return;const el=document.querySelector('.chat-content');if(el)window.__panelFrames.push({x:new DOMMatrixReadOnly(getComputedStyle(el).transform).m41,same:el===window.__panel});requestAnimationFrame(tick)};requestAnimationFrame(tick)}""")
    results={'select':sample(p,lambda:select('我的手机'))}
    if current and mobile:
        a=p.evaluate('window.__watchPanel=false;window.__panelFrames');assert a and all(x['same'] for x in a),'chat panel remounted rather than composited'
        xs=[x['x'] for x in a];assert xs[-1]<2 and min(xs)>=-1.5 and max(xs)<=viewport['width']+2,'panel overshot or failed to settle'
        results['panel_samples']=len(xs)
        if not reduced and not low and cpu==1 and p.evaluate("document.documentElement.dataset.motion==='full'"):assert any(10<x<viewport['width']-10 for x in xs),'no intermediate stable panel position'

    assert p.locator('.chat-stage').count()==1
    if mobile:
        results['back']=sample(p,lambda:p.get_by_role('button',name='返回会话').click())
        assert p.get_by_role('textbox',name='搜索会话').is_visible()
        assert p.locator('.chat-stage').count()==0,'exit chat not released after transition'
        # Revisit a previously loaded chat to benchmark motion, not cold history setup.
        warm=[]
        for _ in range(3):
            warm.append(direct_sample(p,'.conversation-item:first-of-type'))
            assert p.locator('.chat-stage').count()==1
            warm.append(direct_sample(p,'.mobile-back'))
        results['warm_panel_cycles']=warm
        select('我的手机');p.wait_for_timeout(300)
    else:
        if current:
            p.evaluate("""()=>{window.__outline=p=document.querySelector('.unwind-stroke');window.__outlineSamples=[];window.__observeOutline=true;const tick=()=>{if(!window.__observeOutline)return;const el=document.querySelector('.unwind-stroke');if(el)window.__outlineSamples.push({y:el.getBBox().y,length:el.getTotalLength(),same:el===window.__outline});requestAnimationFrame(tick)};requestAnimationFrame(tick)}""".replace("p=document","document"))
        results['change-chat']=sample(p,lambda:select('家庭设备'))
        if current:
            a=p.evaluate('window.__observeOutline=false;window.__outlineSamples')
            assert a and all(x['same'] for x in a),'selected frame remounted'
            ys=[x['y'] for x in a]
            lengths=[x['length'] for x in a];assert min(lengths)>0 and max(lengths)/min(lengths)<1.35,'selected path length discontinuity'
            results['outline_samples']=len(ys)
        # Stress 3 rapid selections. Only final chat must mount; identity and list stable.
        p.evaluate("""()=>{const buttons=[...document.querySelectorAll('.conversation-item')];buttons[0].click();setTimeout(()=>buttons[1].click(),44);setTimeout(()=>buttons[2].click(),88)}""")
        p.wait_for_timeout(480)
        assert p.locator('.chat-stage').count()==1 and p.locator('.chat-heading h2').inner_text()=='工作电脑','rapid selection stale chat'
        select('我的手机');p.wait_for_timeout(260)
        results['warm_select_cycles']=[direct_sample(p,'.conversation-item:nth-of-type(2)'),direct_sample(p,'.conversation-item:nth-of-type(1)'),direct_sample(p,'.conversation-item:nth-of-type(2)'),direct_sample(p,'.conversation-item:nth-of-type(1)')]
    results['attachment']=sample(p,lambda:p.get_by_role('button',name='添加附件').click())
    assert p.get_by_role('button',name='文件 / 图片').is_visible()
    results['attachment-close']=sample(p,lambda:p.get_by_role('button',name='关闭附件菜单').click())
    p.get_by_role('textbox',name='输入消息').fill('平滑动效测试')
    results['send']=sample(p,lambda:p.get_by_role('button',name='发送消息').click())
    assert p.evaluate("window.__qaCalls.some(x=>x[0]==='send_text'&&x[1].text==='平滑动效测试')")
    if mobile:p.get_by_role('button',name='返回会话').click();p.wait_for_timeout(400)
    nav=p.get_by_role('navigation',name='主导航')
    if current:
        p.evaluate("window.__navStable=[...document.querySelectorAll('.ink-nav')].find(n=>n.getBoundingClientRect().width>0).querySelector('.material-nav-stroke')")
    results['nav']=sample(p,lambda:nav.get_by_role('button',name='设备',exact=True).click())
    if current:assert p.evaluate("[...document.querySelectorAll('.ink-nav')].find(n=>n.getBoundingClientRect().width>0).querySelector('.material-nav-stroke')===window.__navStable && !!window.__navStable"),'nav underline remounted'
    # Fast repeated section selection must end at settings, without duplicate app surface.
    p.evaluate("""()=>{const nav=[...document.querySelectorAll('nav')].find(n=>n.getBoundingClientRect().width>0);const b=[...nav.querySelectorAll('button')];b[2].click();setTimeout(()=>b[0].click(),50);setTimeout(()=>b[3].click(),100)}""")
    p.wait_for_timeout(500)
    assert p.get_by_role('heading',name='设置',exact=True).is_visible(),'rapid nav failed to settle'
    assert len(errs)==0,errs
    results['motion_mode']=p.evaluate("document.documentElement.dataset.motion");results['scene_supported']=p.evaluate('window.__sceneSupported');results['scene_count']=p.evaluate('window.__scenes');results['scene_skips_or_failures']=p.evaluate('window.__sceneFailures')
    if current and mobile and not reduced and not legacy:
        assert results['scene_count']==0,'snapshot transition should not be used'
    if current and (reduced or low):assert results['scene_count']==0 and p.evaluate("document.documentElement.dataset.motion==='limited'")
    if current and legacy:assert results['scene_count']==0
    p.screenshot(path=str(OUT/(label+'.png')))
    ctx.close();print(label,results);return results
try:
    current=serve(ROOT/'app/dist',18751)
    previous=os.environ.get('LANPEER_BASELINE_DIST')
    baseline=serve(previous,18752) if previous else None
    time.sleep(.5)
    with sync_playwright() as pw:
        opts={'headless':True,'args':['--no-sandbox','--disable-dev-shm-usage']}
        if os.getenv('CHROMIUM_PATH'):opts['executable_path']=os.environ['CHROMIUM_PATH']
        browser=pw.chromium.launch(**opts)
        results={}
        if baseline:
            for mobile in (False,True):
                label='baseline-mobile' if mobile else 'baseline-desktop';results[label]=run(browser,baseline,label,mobile,False)
        for mobile in (False,True):
            label='034-mobile' if mobile else '034-desktop';results[label]=run(browser,current,label,mobile,True)
        results['034-mobile-cpu4']=run(browser,current,'034-mobile-cpu4',True,True,cpu=4)
        results['034-mobile-reduced']=run(browser,current,'034-mobile-reduced',True,True,reduced=True)
        results['034-mobile-legacy']=run(browser,current,'034-mobile-legacy',True,True,legacy=True)
        results['034-mobile-low-hardware']=run(browser,current,'034-mobile-low-hardware',True,True,low=True)
        browser.close()
    (OUT/'motion-metrics.json').write_text(json.dumps(results,indent=2))
finally:
    for p in servers:p.terminate();p.wait()
