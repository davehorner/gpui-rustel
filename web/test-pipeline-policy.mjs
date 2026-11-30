import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
const engine='../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/compose/nightshade-wgpu/src/renderer/wgpu/';
const source=readFileSync(new URL(engine+'stagger.rs',import.meta.url),'utf8');
const fn=source.match(/export (function compactMaterials\(\) \{[^}]*\})/)?.[1];assert.ok(fn);
function compact(search,userAgent){return new Function('location','navigator','URLSearchParams',`return (${fn})();`)({search},{userAgent},URLSearchParams);}
for(const ua of ['Android Chrome Mobile','iPhone Safari','iPad Safari']) {
  assert.equal(compact('',ua),true,'restore 011e9d7 automatic mobile compact mode');
  assert.equal(compact('?materials=full',ua),false);
}
assert.equal(compact('','Desktop Chrome'),false);
assert.equal(compact('?materials=compact','Desktop Chrome'),true);
assert.equal(compact('?safe=1','Desktop Chrome'),true);
assert.equal(compact('?safe=1&materials=full','Android Chrome Mobile'),false);
assert.ok(!source.includes('deferredScenePipelines'));
assert.ok(!source.includes('materialFieldLoads'));
const build=readFileSync(new URL(engine+'build.rs',import.meta.url),'utf8');
assert.ok(!build.includes('SceneRenderPipeline'));
assert.ok(!build.includes('make_scene'));
const cargo=readFileSync(new URL('../Cargo.toml',import.meta.url),'utf8');
assert.ok(!cargo.includes('[profile.web.package.naga]'));
assert.ok(!cargo.includes('[profile.web.package.naga_oil]'));
console.log('PASS: 011e9d7 mobile material default, explicit overrides, original eager pipeline builder and original web compiler profile');
