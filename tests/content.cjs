// Run with node --test tests/content.cjs. Never connects to the network.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(require.resolve('../extension/content.js'), 'utf8');

/** The page script's own click listener for magnet links. */
function listener(active) {
  let onClick;
  const sent = [];
  const nothing = () => {};
  const document = {
    title: 'A page', querySelector: () => null,
    addEventListener(type, fn) { if (type === 'click') onClick ??= fn; },
    querySelectorAll: () => [], documentElement: { appendChild: nothing },
    createElement: () => { throw new Error('stop here'); }, // the video button, not tested here
  };
  const context = vm.createContext({
    document, location: { href: 'https://example.org/' }, navigator: { userActivation: { isActive: active } },
    chrome: { runtime: { sendMessage: m => sent.push(m), onMessage: { addListener: nothing } }, storage: { onChanged: { addListener: nothing } } },
    addEventListener: nothing, setInterval: nothing, setTimeout: nothing, MutationObserver: class { observe() {} },
  });
  context.window = context.top = context;
  try { vm.runInContext(source, context); } catch (e) { if (!onClick) throw e; }
  return isTrusted => {
    const link = { href: 'magnet:?xt=urn:btih:abc' };
    onClick({ isTrusted, button: 0, target: { closest: () => link }, preventDefault: nothing, stopPropagation: nothing, stopImmediatePropagation: nothing });
    return sent.filter(m => m.type === 'magnet').length;
  };
}

test("a page can't open anydl by faking clicks on magnet links", () => {
  assert.equal(listener(false)(false), 0);
});

test('real clicks, and scripts that react to one, still work', () => {
  assert.equal(listener(true)(true), 1);
  assert.equal(listener(true)(false), 1);
});
