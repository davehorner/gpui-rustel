"""Validate every original repository demo without changing playback."""
import argparse,json,urllib.request
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--url',default='http://127.0.0.1:9637')
p.add_argument('--runtime',help='Retained for compatibility; validation uses the owned runtime')
a=p.parse_args()
def tool(name,**arguments):
    body=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(a.url,data=body,headers={'Content-Type':'application/json'}),timeout=30) as response:reply=json.load(response)
    if 'error' in reply:raise RuntimeError(reply['error'])
    result=reply['result'];value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
    if result.get('isError'):raise RuntimeError(value)
    return value
before=tool('dj_state');reports=[]
for path in sorted(Path('demos').glob('*.strudel')):
    result=tool('dj_validate_score',title=path.stem,source=path.read_text(encoding='utf-8'))
    reports.append(dict(file=path.name,validation=result))
    print(path.name,result['valid'],result['detected_bars'],result['length_source'],flush=True)
assert all(r['validation']['valid'] for r in reports),reports
assert tool('dj_state')['queue']==before['queue'],'validation changed the set'
Path('target/dj-demo-compatibility.json').write_text(json.dumps(reports,indent=2),encoding='utf-8')
print(f"PASS: {len(reports)} original scores validate without wrappers or playback changes")
