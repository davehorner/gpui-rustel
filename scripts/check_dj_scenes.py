"""Exercise a dedicated desktop's scenes, live edits and final-song audio.

Changes playback and session-only catalogue entries. Does not write demo files.
"""
import argparse, json, time, urllib.request
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--url', default='http://127.0.0.1:9637')
p.add_argument('--leave-default-playing', action='store_true')
args = p.parse_args()

def tool(name, **arguments):
    body = json.dumps(dict(jsonrpc='2.0', id=1, method='tools/call', params=dict(name=name, arguments=arguments))).encode()
    with urllib.request.urlopen(urllib.request.Request(args.url, data=body, headers={'Content-Type':'application/json'}), timeout=25) as response:
        reply = json.load(response)
    if 'error' in reply: raise RuntimeError(reply['error'])
    result = reply['result']; value = result.get('structuredContent') or json.loads(result['content'][0]['text'])
    if result.get('isError'): raise RuntimeError(value)
    return value

def control(name, **arguments):
    s = tool('get_music_state')
    if 'session' not in s:
        s = tool('get_music_state', session=next(i for i in s['sessions'] if i.startswith('dj-clock-')))
    return tool(name, session=s['session'], generation=s['generation'], **arguments)

def wait(predicate, seconds=16):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        state = tool('dj_state')
        if predicate(state): return state
        time.sleep(.12)
    raise AssertionError(state)

def configure(tracks, bars=96):
    state = tool('dj_state')
    if state['active']: control('dj_stop')
    state = tool('dj_state')
    tool('dj_queue', expected_revision=state['revision'], queue=[dict(track=t,bars=bars) for t in tracks], overlap_bars=4)
    control('dj_start')
    return wait(lambda s:s['active'] and len(s['decks'])==2)

configure([0,4,1])
before = tool('dj_state')
tool('dj_select_scene', track=0)
draft = tool('get_studio_draft')
source = draft['source'] + '\n// live scene edit regression\n'
draft = tool('set_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], source=source)
deck_b = next(d for d in before['decks'] if d['deck']=='B')
tool('execute_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], session=draft['running_session'], generation=draft['running_generation'])
after = wait(lambda s:any(d['source']==source for d in s['decks']))
assert after['cycle'] >= before['cycle']
assert next(d for d in after['decks'] if d['deck']=='B')['generation'] == deck_b['generation']
print('PASS: on-air scene edit preserves the other session and clock', flush=True)

queue = after['queue']
tool('dj_select_scene', track=8)
other = tool('get_studio_draft')
assert other['source'] != source and tool('dj_state')['queue']==queue
tool('dj_select_scene', track=0)
draft = tool('get_studio_draft')
assert draft['source']==source
print('PASS: selecting actual Rustel scenes only changes the editor', flush=True)

# A syntactically valid but failing scene must not replace the schedule.
tool('dj_select_scene', track=8)
draft = tool('get_studio_draft'); original = draft['source']
draft = tool('set_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], source="throw new Error('scene refused')")
try:
    tool('execute_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], session=draft['running_session'], generation=draft['running_generation'])
except RuntimeError: pass
else: raise AssertionError('failing scene accepted')
assert tool('dj_state')['queue']==queue
tool('set_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], source=original)
print('PASS: failed scene preparation leaves the playing set unchanged', flush=True)

tool('dj_select_scene', track=4)
draft = tool('get_studio_draft'); before = tool('dj_state')
tool('execute_studio_draft', draft_id=draft['draft_id'], expected_revision=draft['revision'], session=draft['running_session'], generation=draft['running_generation'])
after = tool('dj_state')
assert after['queue'][1]['track']==4 and after['queue'][0]['bars']<96
assert before['cycle'] <= after['cycle'] < before['cycle']+8
print('PASS: explicit launch schedules a crossfade at the next bar', flush=True)

# Three synth-only scenes avoid sample loading and authored intro rests.
control('dj_stop')
tracks=[]
for i, note in enumerate(['c4','e4','g4']):
    s=tool('dj_state')
    imported=tool('dj_import_score', expected_revision=s['revision'], title=f'DJ session audio check {i+1}', source=f"// @dj bars=8\nvoice: note('{note}').s('sine').gain(.2).sustain(1).release(.1)", bars=8)
    tracks.append(imported['imported_track'])
configure(tracks, bars=8)
observations=[]; until=time.monotonic()+42
while time.monotonic()<until:
    state=tool('dj_state')
    observations.append({k:state.get(k) for k in ['cycle','current','active','output_peak','gains']})
    if not state['active']: break
    time.sleep(.15)
assert not state['active'], state
for current in range(3):
    sounding=[o['output_peak'] or 0 for o in observations if o['active'] and o['current']==current]
    assert sounding and max(sounding)>.01, (current,sounding)
assert state['cycle']>=16, state
Path('target/dj-scenes-check.json').write_text(json.dumps(observations,indent=2),encoding='utf-8')
print('PASS: all three scenes, including the reused final session, produced post-mix audio without Stop/Play', flush=True)

if args.leave_default_playing:
    state=tool('dj_state')
    tool('dj_queue',expected_revision=state['revision'],queue=[dict(track=i,bars=96) for i in range(8)],overlap_bars=8)
    control('dj_start');wait(lambda s:s['active'])
    print('Default scene set is playing',flush=True)
