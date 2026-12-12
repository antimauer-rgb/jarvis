import re,html,time,urllib.request
def get(u): return urllib.request.urlopen(urllib.request.Request(u,headers={'User-Agent':'Mozilla/5.0'}),timeout=30).read().decode('utf-8','ignore')
time.sleep(30)
ids=re.findall(r'actions/runs/(\d+)',get('https://github.com/antimauer-rgb/jarvis/actions'))
rid=ids[0]; print('run',rid)
for _ in range(60):
    t=get(f'https://github.com/antimauer-rgb/jarvis/actions/runs/{rid}')
    x=html.unescape(re.sub(r'<[^>]+>',' ',t)); x=re.sub(r'\s+',' ',x)
    m=re.search(r'Status (Success|Failure|Cancelled)',x)
    if m:
        print('STATUS',m.group(1))
        i=x.find('cargo check, kod wyjscia')
        print(x[i:i+3500] if i>=0 else 'brak podsumowania')
        break
    time.sleep(20)
