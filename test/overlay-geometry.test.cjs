const test = require('node:test');
const assert = require('node:assert/strict');
const {point, beside, aboveOrBelow} = require('../src/ui/overlay-geometry.js');

const view = {width: 360, height: 440};
const anchor = (left, top, width, height) => ({left, top, right: left+width, bottom: top+height});

test('an edge click keeps a small context menu inside the viewport', () => {
  assert.deepEqual(point(view, {width: 240, height: 300}, 359, 439), {left: 110, top: 130});
});

test('a submenu opens on the left when its right edge would collide with the window', () => {
  assert.deepEqual(beside({width: 750, height: 500}, {width: 220, height: 160}, anchor(400,370,320,40)), {left: 173, top: 330});
  assert.deepEqual(beside(view, {width: 180, height: 100}, anchor(12,30,95,30)), {left: 114, top: 30});
});

test('an anchored list fits below when it can and above near the lower edge', () => {
  assert.deepEqual(aboveOrBelow(view, {width: 190, height: 130}, anchor(24,90,170,40)), {left: 24, top: 137, height: 130});
  assert.deepEqual(aboveOrBelow(view, {width: 190, height: 210}, anchor(250,385,95,40)), {left: 160, top: 168, height: 210});
});

test('an oversized list remains scrollable even when the anchor uses most of a short viewport', () => {
  assert.deepEqual(aboveOrBelow({width: 300,height: 170}, {width: 220,height: 300}, anchor(20,54,225,60)), {left: 20, top: 64, height: 96});
});
