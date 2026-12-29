import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { create } from 'jsondiffpatch/with-text-diffs';
import fast from 'fast-json-patch';
const root = new URL('../', import.meta.url);
const path = s => fileURLToPath(new URL(s, root));
const dp = create({ objectHash: v => v?.id === undefined ? undefined : JSON.stringify(v.id), textDiff: { minLength: 1 } });
const clone = structuredClone;
let seed = 20260930;
const rand = n => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed % n; };
// Node 20 lacks JSON.parse reviver source text. Inspect validated JSON tokens
// before JSON.stringify rewrites a fixture for the native runner.
function decimalKey(token) {
  const [, sign, whole, fraction = '', exponent = '0'] =
    /^(-?)(\d+)(?:\.(\d+))?(?:e([+-]?\d+))?$/i.exec(token);
  const digits = (whole + fraction).replace(/^0+/, '');
  if (!digits) return sign + '0';
  const coefficient = digits.replace(/0+$/, '');
  return sign + coefficient + 'e' + (Number(exponent) - fraction.length + (digits.length - coefficient.length));
}
function readCases(raw) {
  const cases = JSON.parse(raw);
  for (const [, token] of raw.matchAll(/"(?:[^"\\]|\\.)*"|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g)) {
    if (!token) continue; // Opaque JSON string, which may itself contain numbers.
    const value = Number(token);
    const wire = String(value);
    if (!Number.isFinite(value) || (wire !== token && decimalKey(wire) !== decimalKey(token))) {
      throw new Error('interop fixture number changes in JavaScript transport: ' + token.slice(0, 80));
    }
  }
  return cases;
}
const cases = readCases(fs.readFileSync(path('tests/fixtures/correctness.json'), 'utf8'));
for (let i=0;i<600;i++) {
  const a = Array.from({length:rand(50)}, (_,id)=>({id: id%13,v:rand(100), nested:{flag:rand(2)===1}}));
  const b = clone(a).filter(()=>rand(5)!==0);
  for (let j=b.length-1;j>0;j--) { const k=rand(j+1); [b[j],b[k]]=[b[k],b[j]]; }
  for (let j=0;j<rand(6);j++) b.splice(rand(b.length+1),0,{id:rand(13),v:rand(100),nested:{flag:true}});
  for (const v of b) if (rand(4)===0) v.v++;
  cases.push({name:`keyed-mixed-${i}`,left:{items:a},right:{items:b}});
}
for (let i=0;i<100;i++) {
  const words = ['ASCII text /%+\n','中文字符与空格 ','😀🐱🦀👩🏽‍💻 ', 'éΚαλημέρα ','\u0000\r\n'];
  const a = words[i%words.length].repeat(30);
  const b = Array.from(a);
  for (let j=0;j<8;j++) b.splice(rand(b.length+1),rand(4),...Array.from(words[rand(words.length)]));
  cases.push({name:`text-${i}`,left:a,right:b.join('')});
}
// The Rust apply report is joined by name; sharing a key can hide a missing or failed row.
const caseNames = new Set();
for (const {name} of cases) {
  if (typeof name !== 'string' || !name.trim()) throw new Error('interop fixture needs a nonblank name');
  if (caseNames.has(name)) throw new Error(`duplicate interop fixture name: ${name}`);
  caseNames.add(name);
}
fs.mkdirSync(path('results'),{recursive:true});
// Preserve the tracked historical reports and never mix two runs' inputs.
const runDir = fs.mkdtempSync(path('results/interop-'));
const output = name => join(runDir, name);
console.error(`Interop output: ${runDir}`);
fs.writeFileSync(output('interop-inputs.json'),JSON.stringify(cases));
const runner = path('target/release/examples/fixture_runner');
function rust(mode,file) {
  const result = spawnSync(runner,[mode,file],{encoding:'utf8',maxBuffer:50*1024*1024,timeout:60000});
  if (result.error) throw result.error;
  if (!result.stdout) throw new Error(result.stderr);
  return {status:result.status, results:JSON.parse(result.stdout)};
}
const generated = rust('generate',output('interop-inputs.json'));
fs.writeFileSync(output('rust-deltas.json'),JSON.stringify(generated.results));
const results = []; const incoming = [];
for (let i=0;i<cases.length;i++) {
  const c=cases[i], r=generated.results[i]; const result={name:c.name};
  try {
    if (!r.ok) throw new Error(r.error);
    const actual = r.delta===null ? clone(c.left) : dp.patch(clone(c.left),clone(r.delta));
    const original = r.inverse===null ? clone(c.right) : dp.patch(clone(c.right),clone(r.inverse));
    const rfc = fast.applyPatch(clone(c.left),r.json_patch,true,true).newDocument;
    result.rust_delta_js_forward=isDeepStrictEqual(actual,c.right);
    result.rust_inverse_js_backward=isDeepStrictEqual(original,c.left);
    result.rust_rfc_js_forward=isDeepStrictEqual(rfc,c.right);
  } catch(e) { result.rust_delta_error=e.message; }
  try {
    const delta=dp.diff(c.left,c.right)??null;
    const inverse=delta===null?null:dp.reverse(delta);
    incoming.push({...c,delta,inverse});
    const native=delta===null?clone(c.left):dp.patch(clone(c.left),clone(delta));
    const nativeBack=inverse===null?clone(c.right):dp.patch(clone(c.right),clone(inverse));
    result.js_native_forward=isDeepStrictEqual(native,c.right);
    result.js_native_backward=isDeepStrictEqual(nativeBack,c.left);
  } catch(e) { result.js_generation_error=e.message; }
  results.push(result);
}
fs.writeFileSync(output('js-deltas.json'),JSON.stringify(incoming));
const applied=rust('apply',output('js-deltas.json'));
fs.writeFileSync(output('js-deltas-rust-check.json'),JSON.stringify(applied.results));
const byName=new Map(applied.results.map(r=>[r.name,r]));
for (const r of results) {
  const incoming=byName.get(r.name);
  r.js_delta_rust_roundtrip=incoming?.ok??false;
  if (!incoming?.ok) r.js_delta_rust_error=incoming?.error??'no delta';
}
fs.writeFileSync(output('interop.json'),JSON.stringify(results,null,2));
const fields=['rust_delta_js_forward','rust_inverse_js_backward','rust_rfc_js_forward','js_native_forward','js_delta_rust_roundtrip'];
const selfVerified=results.filter(r=>r.js_native_backward===true);
const inverseCases=[], notChecked=[];
for (const {name} of selfVerified) {
  const row=byName.get(name);
  if (typeof row?.upstream_inverse_valid === 'boolean') {
    inverseCases.push(row);
  } else {
    // A forward/apply failure can return before the runner inspects the inverse.
    notChecked.push({name,error:row?.error??(row?'no inverse validation result':'no Rust apply result')});
  }
}
const summary={cases:cases.length, counts:Object.fromEntries([...fields,'js_native_backward'].map(f=>[f,results.filter(r=>r[f]===true).length])),
  upstream_inverse_compatibility: {
    js_self_successes: selfVerified.length,
    not_checked: notChecked,
    malformed: inverseCases.filter(r=>r.upstream_inverse_valid===false).map(r=>({name:r.name,error:r.upstream_inverse_error})),
    strict_successes: inverseCases.filter(r=>r.upstream_inverse_ok).length,
    zero_error_fuzzy_successes: inverseCases.filter(r=>r.upstream_inverse_zero_error_fuzzy_ok).length,
    default_fuzzy_successes: inverseCases.filter(r=>r.upstream_inverse_fuzzy_ok).length,
    valid_fuzzy_failures: inverseCases.filter(r=>r.upstream_inverse_valid===true&&r.upstream_inverse_fuzzy_ok===false).map(r=>({name:r.name,error:r.upstream_inverse_fuzzy_error??'output differs from baseline'})),
  },
  upstream_inverse_failures:results.filter(r=>r.js_native_backward!==true).map(r=>r.name),
  failures:results.filter(r=>fields.some(f=>r[f]!==true))};
fs.writeFileSync(output('interop-summary.json'),JSON.stringify(summary,null,2));
console.log(JSON.stringify({...summary,upstream_inverse_failures:summary.upstream_inverse_failures.length,failures:summary.failures.slice(0,8)},null,2));
if(summary.failures.length) process.exitCode=1;
