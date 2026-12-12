import re,html,time,urllib.request,sys
def get(u):
    return urllib.request.urlopen(urllib.request.Request(u,headers={'User-Agent':'Mozilla/5.0'}),timeout=30).read().decode('utf-8','ignore')
sha='38960cf'
rid=None
for _ in range(20):
    t=get('https://github.com/antimauer-rgb/jarvis/actions')
    for m in re.finditer(r'actions/runs/(\d+)',t):
        pass
    ids=re.findall(r'actions/runs/(\d+)',t)
    if ids: rid=ids[0]; break
    time.sleep(10)
print('run',rid)
for _ in range(60):
    t=get(f'https://github.com/antimauer-rgb/jarvis/actions/runs/{rid}')
    txt=html.unescape(re.sub(r'<[^>]+>',' ',t)); txt=re.sub(r'\s+',' ',txt)
    m=re.search(r'Status (Success|Failure|Cancelled)',txt)
    if m:
        print('STATUS',m.group(1))
        for a in re.finditer(r'(error[^ ]*:[^<]{0,300})',txt):
            pass
        errs=re.findall(r'(?:error(?:\[E\d+\])?:[^\n]{0,260})',txt)
        for e in errs[:20]: print('ERR',e[:300])
        break
    time.sleep(20)
