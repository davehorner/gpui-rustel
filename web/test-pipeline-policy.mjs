import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';

// Exercise the actual inline browser functions used by the WASM binding.
const source=readFileSync(new URL('../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/compose/nightshade-wgpu/src/renderer/wgpu/stagger.rs',import.meta.url),'utf8');
function evaluate(name,search,userAgent) {
  const fn=source.match(new RegExp('export (function '+name+'\\(\\) \\{[^}]*\\})'))?.[1];
  assert.ok(fn,'Missing browser policy: '+name);
  return new Function('location','navigator','URLSearchParams',`return (${fn})();`)({search},{userAgent},URLSearchParams);
}
for(const userAgent of ['Android Chrome Mobile','iPhone Safari','iPad Safari']) {
  assert.equal(evaluate('deferredScenePipelines','',userAgent),false,'mobile should restore eager creation');
  assert.equal(evaluate('deferredScenePipelines','?pipelines=deferred',userAgent),true);
  assert.equal(evaluate('compactMaterials','',userAgent),false,'full materials remain the default');
  assert.equal(evaluate('compactMaterials','?materials=compact',userAgent),true);
}
assert.equal(evaluate('deferredScenePipelines','','Desktop Chrome'),true);
assert.equal(evaluate('deferredScenePipelines','?pipelines=eager','Desktop Chrome'),false);
assert.equal(evaluate('materialFieldLoads','','Android Chrome Mobile'),false,'experimental shader rewrite must be opt-in');
assert.equal(evaluate('materialFieldLoads','?materialLoads=fields','Android Chrome Mobile'),true);
assert.equal(evaluate('materialFieldLoads','?materialLoads=copy','Android Chrome Mobile'),false);
console.log('PASS: independent eager/deferred policy, mobile rollback, full-material default and opt-in shader experiment');
