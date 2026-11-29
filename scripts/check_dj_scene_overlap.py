"""A launch during a crossfade must preserve both songs and schedule the scene."""
import json,time,urllib.request
URL='http://127.0.0.1:9637'
def tool(name,**arguments):
    body=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(URL,data=body,headers={'Content-Type':'application/json'}),timeout=65) as response:r=json.load(response)
    assert 'error' not in r,r
    result=r['result']; value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
    assert not result.get('isError'),value
    return value
def wait(check):
    until=time.monotonic()+20
    while time.monotonic()<until:
        s=tool('dj_state')
        if check(s):return s
        time.sleep(.15)
    raise AssertionError(s)
s=tool('dj_state')
if s['active']:tool('dj_stop',**s['transport'])
s=tool('dj_state')
tool('dj_queue',expected_revision=s['revision'],queue=[dict(track=i,bars=16) for i in [0,1,2]],overlap_bars=4)
music=tool('get_music_state')
if 'session' not in music:music=tool('get_music_state',session=next(i for i in music['sessions'] if i.startswith('dj-clock-')))
tool('dj_start',session=music['session'],generation=music['generation'])
s=wait(lambda s:s['active'] and s.get('transport'))
tool('dj_select_scene',track=3)
draft=tool('get_studio_draft')
tool('dj_mix_next',**s['transport'])
s=wait(lambda s:12.1<s['cycle']<15.9)
assert s['current']==0,s
reply=tool('execute_studio_draft',draft_id=draft['draft_id'],expected_revision=draft['revision'],session=draft['running_session'],generation=draft['running_generation'])
s=tool('dj_state')
assert s['active'],s
assert s['queue'][0]==dict(track=0,title=s['catalogue'][0]['title'],bars=16),s['queue']
assert [e['track'] for e in s['queue'][:3]]==[0,1,3],s['queue']
assert reply['acknowledged'],reply
print('PASS: scene launched during overlap without rejecting or replacing the two sounding songs',flush=True)
