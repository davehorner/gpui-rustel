"""Live queue integration test for a dedicated owned desktop session.

Replaces playback with a short test queue, exercises edits on the running clock,
then leaves the default eight-song DJ queue playing. Uses the existing MCP port.
"""
import argparse,json,time,urllib.request
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--url',default='http://127.0.0.1:9620')
args=parser.parse_args()
def tool(name,**arguments):
    body=json.dumps(dict(jsonrpc='2.0',id=1,method='tools/call',params=dict(name=name,arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(args.url,data=body,headers={'Content-Type':'application/json'}),timeout=25) as response:reply=json.load(response)
    if 'error' in reply:raise RuntimeError(reply['error'])
    result=reply['result'];value=result.get('structuredContent') or json.loads(result['content'][0]['text'])
    if result.get('isError'):raise RuntimeError(value)
    return value
def music_state():
    s=tool('get_music_state')
    if 'session' not in s:s=tool('get_music_state',session=next(v for v in s['sessions'] if v.startswith('dj-clock-')))
    return s

def control(name,**arguments):
    s=music_state();return tool(name,session=s['session'],generation=s['generation'],**arguments)
def wait(predicate,seconds=16):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        s=tool('dj_state')
        if predicate(s):return s
        time.sleep(.15)
    raise AssertionError(s)
def configure(tracks,bars=32):
    s=tool('dj_state')
    before=music_state();cycle=s['cycle'];was_active=s['active']
    tool('dj_queue',expected_revision=s['revision'],queue=[dict(track=t,bars=bars) for t in tracks],overlap_bars=4)
    s=wait(lambda s:not s['updating'])
    assert [e['track'] for e in s['queue']]==tracks,s
    if was_active:
        after=music_state()
        assert s['active'] and s['cycle']>=cycle-.1 and s['cycle']<cycle+7,s
        assert before['generation']>>32==after['generation']>>32,'runtime was restarted'
        assert before['session']==after['session'],'DJ clock session changed'
    return s
s=tool('dj_state');assert 'updating' in s,'live queue support is missing'
if s['active']:control('dj_stop');wait(lambda s:not s['active'])
configure([0,4,1]);control('dj_start');wait(lambda s:s['active'] and s['cycle']>=1.5)
configure([0,1,4]);print('PASS: reorder upcoming songs without resetting the clock',flush=True)
configure([0,1,4,7]);print('PASS: append while playing',flush=True)
configure([0,4,7]);print('PASS: remove upcoming song while playing',flush=True)
try:configure([2,4,7])
except RuntimeError:pass
else:raise AssertionError('on-air song edit accepted')
control('dj_mix_next');wait(lambda s:s['cycle']>=28)
assert tool('dj_state')['protected_count']>=2
configure([0,4,3,7]);print('PASS: future queue edit during A/B overlap',flush=True)
assert tool('dj_state')['auto'],'live reload disabled Auto'
control('dj_stop');wait(lambda s:not s['active'])
s=tool('dj_state');tool('dj_queue',expected_revision=s['revision'],queue=[dict(track=i,bars=96) for i in range(8)],overlap_bars=8)
control('dj_start');wait(lambda s:s['active'])
print('Full eight-song DJ queue is playing',flush=True)
