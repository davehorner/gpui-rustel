"""Use a dedicated desktop to verify Stage follows handoffs independently of Studio."""
import argparse,json,time,urllib.request
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--url',default='http://127.0.0.1:9637')
a=p.parse_args()
def tool(name,**arguments):
    body=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(a.url,data=body,headers={'Content-Type':'application/json'}),timeout=25) as response:reply=json.load(response)
    if 'error' in reply:raise RuntimeError(reply['error'])
    result=reply['result'];value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
    if result.get('isError'):raise RuntimeError(value)
    return value
def control(name):
    s=tool('get_music_state')
    if 'session' not in s:s=tool('get_music_state',session=next(v for v in s['sessions'] if v.startswith('dj-clock-')))
    return tool(name,session=s['session'],generation=s['generation'])
def wait(predicate,seconds=15):
    until=time.monotonic()+seconds
    while time.monotonic()<until:
        s=tool('dj_state')
        if predicate(s):return s
        time.sleep(.12)
    raise AssertionError(s)
before=tool('dj_state')
if before['active']:control('dj_stop')
s=tool('dj_state')
tool('dj_queue',expected_revision=s['revision'],queue=[dict(track=i,bars=8) for i in [0,4,1]],overlap_bars=4)
control('dj_start');wait(lambda s:s['active'] and s.get('stage'))
tool('dj_select_scene',track=0)
overlap_before_handoff=False
seen=set();until=time.monotonic()+38
while time.monotonic()<until:
    s=tool('dj_state');stage=s.get('stage')
    assert stage and stage['session'].startswith('dj-deck-'),s
    source=tool('get_music_score',session=stage['session'])['source']
    assert not source.startswith('// DJ transport:'),source
    seen.add(stage['title'])
    view=s.get('stage_view') or {}
    active={g['index'] for g in view.get('songs',[]) if g['active']}
    if 4.2<s['cycle']<5.8 and stage['title']==s['catalogue'][0]['title']:
        assert active=={0,1},s
        overlap_before_handoff=True
    if s['current']==2:break
    time.sleep(.2)
assert seen=={s['catalogue'][i]['title'] for i in [0,4,1]},seen
assert overlap_before_handoff,'Incoming tracks never appeared before the primary song switched'
assert len(s['stage_view']['songs'])==3,s
draft=tool('get_studio_draft')
assert draft['scene'].startswith('Bachata seda de medianoche'),draft['scene']
assert s['stage']['title']=='Bachata cafe y lluvia'
print('PASS: A, B and reused A Stage/code targets follow music while Studio stays on the original scene',flush=True)
control('dj_stop');s=tool('dj_state')
tool('dj_queue',expected_revision=s['revision'],queue=[dict(track=e['track'],bars=e['bars']) for e in before['queue']],overlap_bars=before['overlap_bars'])
control('dj_start');wait(lambda s:s['active'])
print('Restored the original set',flush=True)
