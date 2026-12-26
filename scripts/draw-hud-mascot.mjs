// Source art for the shared native/WebView HUD sprite sheet.
// Rebuild with `node scripts/draw-hud-mascot.mjs` (Node 22+). Each cell is 28×16.
// Dots leave previous layers untouched. A/a pick up the activity's suit colours.
import { mkdirSync, writeFileSync } from 'node:fs';
import { crc32, deflateSync } from 'node:zlib';
import { drawStage } from './activity-scenes.mjs';

const width = 28, height = 16, frames = 12;
const colors = {
  K: '10152b', V: '232442', D: '4d5172', S: '8094c5', L: 'bed8f2', W: 'fff6df',
  E: '4cfae3', Y: 'ffdc65', O: 'ff9d38', R: 'f44f55', P: 'ff99af', B: '4079d7',
  F: 'ffffff', T: 'ebae75', N: '5675a9', I: '9eecff',
  C: '61d5ff', G: '48d88c', g: '158c78', M: 'b3f476', U: 'b98aff', u: '8352dc',
};

function drawFrame(art, frame) {
  const pixels = Array.from({ length: height }, () => Array(width).fill('.'));
  function stamp(x, y, ...rows) {
    rows.forEach((row, dy) => [...row].forEach((c, dx) => {
      if (c === '.') return;
      const color = c === 'A' ? art.bright : c === 'a' ? art.shade : c;
      if (!colors[color] || !pixels[y + dy]?.[x + dx]) {
        throw new Error(`${art.id} frame ${frame}: invalid pixel ${c} at ${x + dx},${y + dy}`);
      }
      pixels[y + dy][x + dx] = color;
    }));
  }

  // The same pair of gold-tipped ears, porcelain shell and LED face in every pose.
  function head(x, y, closed = false) {
    stamp(x, y,
      'KKK......KKK.',
      'KWOK....KOWK.',
      'KLWYKKKKYWWK.',
      '.KWWFFFFFWWK.',
      'KLWKVVVVVVVWK',
      'KAWVVEWVVWEVK',
      'KaaKVEEVVEEVK',
      'KNaKPVVSSVVPK',
      '.KLWKVVVVVVK.',
      '..KKLLLLLKK..');
    if (closed) stamp(x + 4, y + 5, 'VVVVVVVV', 'VEEVVEEV', 'PVVVVVVP');
    else if (art.id === 'game') stamp(x + 4, y + 5, 'VVYVVYVV', 'VYYVVYYV');
    else if (art.id === 'eco' && frame >= 7) stamp(x + 4, y + 5, 'VEEVVEEV', 'EVVEVVEV');
    else if (frame === 4 || frame === 5) stamp(x + 4, y + 5, 'VIVVVIVV', 'VEEVVEEV');
  }

  function suit(x, y) {
    stamp(x, y, '..KKKKKK.', '.KAAAAAaK', 'KaLWWWWaK', 'KaaWWLaaK', '.KKKKKKK.');
  }
  function hand(x, y) {
    stamp(x, y, '.KK.', 'KFWK', 'KLLK');
  }

  // The forepaws alternate between tapping a key and lifting off the keyboard.
  function desk() {
    const movie = art.id === 'video';
    const edit = art.id === 'edit';
    const key = frame % 4;
    const lean = movie ? +(frame === 8 || frame === 9) : +(frame >= 3 && frame <= 6);
    stamp(0, 10, 'KKK', 'KaK', 'KAK', 'KaaKKKKKK', '.KSSSSSSK', '..KKKKKKK');
    suit(3, 10);
    const dip = +(movie ? frame < 7 : frame === 0 || frame === 1 || frame === 5 || frame >= 9);
    head(1 + lean, dip, frame === 10);
    stamp(9, 13, 'KKKKKKKKKKKKKKKKKK', 'KNNSNNNNSSSSSSSSSK', '.KKKKKKKKKKKKKKKK.');
    stamp(11, 12, 'LSLSLSL');
    if (movie) {
      stamp(1 + lean, 4 + dip, '.KKK', 'KAAaK', 'KAWaK', 'KaaaK', '.KKK');
      // A drink with a bent straw. The other hand skips ahead on the keyboard.
      const sip = +(frame >= 2 && frame <= 5);
      stamp(5 + sip, 10 - sip, '...RR', '..R..', 'KWWWK', 'KRWRK', '.RWR.', '.KKK.');
      hand(10 + lean, lean ? 10 : 11);
    } else {
      stamp(5, 11, 'aAAAAAAAAa', 'aaKKKKKKKK');
      hand(11 + (edit ? Math.floor(frame / 4) % 2 : lean), key === 2 || (edit && frame > 6) ? 11 : 10);
      hand(7 + lean, key === 0 || (edit && key === 3) ? 11 : 10);
      if (edit) stamp(1 + lean, 5 + dip, '.PP', 'PRR', 'PRR', '.KK');
      if (key % 2 === 0) stamp(key === 0 ? 10 : 15, 13, 'A');
    }

    if (art.id === 'balanced') {
      stamp(15, 6,
        '..KKKKKKKKK', '..KLLLLLLSK', '.KDDDDYYDK.', '.KDDDYYDDK.',
        '.KDDYYYYDK.', 'KDDDDYYDK..', 'KDDDDYDDK..', 'KKKKKKKKK..');
      if (frame >= 6 && frame < 9) stamp(19, 8, '..WW', '.WW', 'WWWW', '.WW', '.W');
      const spark = frame % 6;
      if (spark === 2) stamp(19, 1, '.Y', 'YFY', '.Y');
      else if (spark < 4) stamp(20, 4 - spark, 'Y');
      if (frame > 6) stamp(24, 3, 'C');
      return;
    }

    stamp(16, 1,
      '.KKKKKKKKKK.', 'KAAAAAAAAAAK', 'KDVVVVVVVVDK', 'KDVVVVVVVVDK',
      'KDVVVVVVVVDK', 'KDVVVVVVVVDK', 'KDVVVVVVVVDK', 'KDVVVVVVVVDK',
      'KDVVVVVVVVDK', 'KSSSSSSSSSWK', '.KKKKSSKKKK.', '...KLLLLK...');
    if (movie) {
      stamp(18, 3, 'BBBWBBBB', 'BBBWWBBB', 'uBBWWWWB', 'uuBWWBBu', 'uuuWBBBu');
      stamp(18 + (frame % 3), 4, 'C');
      stamp(18, 8, 'R'.repeat(1 + Math.floor(frame * 8 / frames)));
      stamp(18 + Math.floor(frame * 8 / frames), 8, 'W');
    } else if (edit) {
      stamp(18, 3, 'UUUU.CCC', 'uuuu.BBB', 'VPPPP.VV', 'VRRRR.VV', 'CC.GGGGG', 'BB.ggggg');
      const playhead = [0,1,2,3,4,5,6,7,6,5,3,1][frame];
      stamp(18 + playhead, 3, 'Y', 'W', 'W', 'W', 'W', 'W');
    } else {
      // Four views of a turning, three-shaded cube above a render bar.
      const cube = [
        ['..LL..', 'LLWWLL', 'UULLuu', 'UUUuuu', '..Uu..'],
        ['..LL..', 'LLWWLL', 'ULLuuu', 'UUuuuu', '..uu..'],
        ['..LL..', '.LWWL.', '.UUUU.', '.UUUU.', '..uu..'],
        ['..LL..', 'LLWWLL', 'UUULLu', 'UUUUuu', '..UU..'],
      ][frame % 4];
      stamp(19, 3, ...cube);
      stamp(18, 8, 'E'.repeat(1 + Math.floor(frame * 8 / frames)));
    }
  }

  function game() {
    const stride = frame % 6;
    const fire = frame === 3 || frame === 6;
    const kick = +fire;
    const bob = +(stride === 1 || stride === 4);
    const x = 2 - kick;
    const feet = [
      ['..KaK.KaKK', '..KLK.KWWK', '..KKK.KKKK'],
      ['...KaKKaK', '...KWKaK', '...KKKK'],
      ['.KKaK..KaKK', '.KLK...KWWK', '.......KKKK'],
      ['..KaK.KaKK', '..KWK.KLLK', '..KKK.KKKK'],
      ['...KaKKaK', '...KaKWK', '.....KKK'],
      ['.KKaK..KaKK', '.KWK...KLLK', '.......KKKK'],
    ][stride];
    stamp(x, 13, ...feet);
    // The loose tail of the scarf whips back on each footfall.
    stamp(0, 8 + bob, stride < 3 ? 'RR...KK' : '...RRKK', '.ORRROO', '...RROO');
    suit(x + 2, 9 + bob);
    head(x, bob);
    stamp(x, 4 + bob, '.RRRRRRROOYO');
    stamp(x + 1, 5 + bob, 'RO', 'RR');
    const mx = x + 8, my = 7 + bob - kick;
    stamp(mx, my,
      '...KKKK......', '..KDEEKKKKKK.', 'KKKLLLSSSSDKK', 'KSOORYYODLLWK',
      'KDDKaaaDDKKaK', '.KKDKKKKKKKK.', '..KK.........');
    hand(mx - 2, my + 3);
    hand(mx + 6, my + 3);
    if (fire) stamp(mx + 13, my + 1, '.O..', 'YYO.', 'WYYYO', 'YYO.', '.O..');
    if (frame === 4 || frame === 7) stamp(24, my + 1, '..O', '...Y', '.OY');
    if (stride === 2 || stride === 5) stamp(0, 14, 'LS', '..D');
  }

  function flight() {
    const y = [1,1,0,0,0,0,1,1,2,2,2,1][frame];
    const x = 10 + +(frame >= 3 && frame <= 8);
    // Twin fins, exhaust, trailing boots, then the leading fist.
    stamp(x - 4, y + 7, '.KKKKK', 'KSLWSSK', 'KSOOaaK', 'KSOOaaK', '.KKKKK');
    const plume = [
      ['...ORR', '.ROYWW', '...ROO'], ['....OR', '..RYWW', '...ROO'],
      ['..RORR', 'ROYYWW', '..ROOO'],
    ][frame % 3];
    stamp(x - 10, y + 8, ...plume);
    stamp(x - 3, y + 11, 'KKKKKKKK', 'KLLaaaKK', '.KKKKKK');
    suit(x, y + 9);
    head(x, y, frame === 9);
    hand(x + 5, y + 10);
    hand(x + 12, y + 8);
    stamp(1 + (11 - frame) % 7, 4, 'YOO');
    stamp(22 - frame, 15, 'OS');
    stamp(x, y + 4, 'RRROOOOO');
    stamp(x + 9, y + 10, 'KOOW', '.KYL');
  }

  function garden() {
    const tip = +(frame >= 2 && frame <= 7);
    stamp(2, 13, 'KaaKKaaK', 'KWWKKWWK', 'KKKKKKKK');
    suit(2, 9);
    head(0, tip, frame === 9);
    // Lift the watering can, pour, then settle back as the flower opens.
    stamp(10, 9 - tip, '..KKKK...KK', '.KCCCCK.KCC', 'KAKLCCKKCK.',
      'KAKCCCCCK..', '.KBBBBBKK..', '..KKKKK....');
    hand(8, 11 - tip);
    stamp(20, 11, 'KOOOOOOK', 'KRRRRRRK', '.KORRRK.', '.KORRRK.', '..KKKK..');
    const top = [8,8,8,8,7,7,6,6,6,6,6,7][frame];
    stamp(21, top, '...M', 'MM.G.GG', '.GGGgg');
    stamp(24, 10, 'g');
    if (top === 6) {
      stamp(24, 9, 'G', 'g');
      stamp(22, 2, '.PP.', 'PPPP', 'PYYP', '.RR.');
    }
    if (tip) stamp(21 + frame % 3, 8 + frame % 3, 'I');
    if (frame === 7 || frame === 8) stamp(20, 2, 'Y');
  }

  function sleep() {
    const rise = +(frame < 4 || frame >= 10);
    stamp(2, 9, '.KKKKKKKKKKKKKKKKKK.', 'KLLLLLLLLLLLLLLLLLLK', 'KWSSSSSSSSSSSSSSSSWK',
      'KWWLLLLLLLLLLLLLLWWK', '.KKKKKKKKKKKKKKKKKK.');
    head(6, 3 - rise, true);
    stamp(2, 10, '..KKKKKK.......KKKKK', '.KAAAAAAKKKKKKKAAAAAK', 'KUuUUuUUUUUUUUuUUuUUK',
      'KuuuuUuuuUuuuuUuuuuUK', 'KLLLSSLSSLLLSSLSSLLLK', '.KKKKKKKKKKKKKKKKKKK');
    hand(11, 10 - rise);
    hand(15, 10 - rise);
    stamp(0, 1, '..YY', '.YY', 'YY', 'YY...Y', '.YYYY', '..YY');
    const t = frame % 6;
    stamp(20 + Math.floor(t / 2), 6 - t, 'CCC', '.C.', 'CCC');
    if (frame >= 6 && frame < 10) stamp(24, 1, 'LLL', '.L', 'LLL');
  }

  ({ balanced: desk, freedom: flight, eco: garden, ultra: sleep, game, render: desk, edit: desk, video: desk })[art.id]();
  return pixels;
}

const activities = [
  ['balanced', 'C', 'B'], ['freedom', 'Y', 'O'], ['eco', 'M', 'g'], ['ultra', 'U', 'u'],
  ['game', 'O', 'R'], ['render', 'U', 'u'], ['edit', 'P', 'R'], ['video', 'C', 'B'],
];
const pixels = activities.flatMap(([id, bright, shade]) => {
  const strip = Array.from({ length: frames }, (_, f) => drawFrame({ id, bright, shade }, f));
  return strip[0].map((_, y) => strip.flatMap(cell => cell[y]));
});

// Minimal RGBA PNG, unfiltered rows. The native blitter expects binary alpha.
function u32(n) {
  const b = Buffer.alloc(4);
  b.writeUInt32BE(n);
  return b;
}
function chunk(type, data) {
  const buf = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([u32(data.length), buf, u32(crc32(buf))]);
}
const palette = Object.fromEntries(Object.entries(colors).map(([k, hex]) => [k, Buffer.from(hex + 'ff', 'hex')]));
palette['.'] = Buffer.alloc(4);
function writePng(name, rows) {
  const png = Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', Buffer.concat([u32(rows[0].length), u32(rows.length), Buffer.from([8, 6, 0, 0, 0])])),
    chunk('IDAT', deflateSync(Buffer.concat(rows.flatMap(row => [Buffer.alloc(1), ...row])), { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
  writeFileSync(new URL(`../src/assets/${name}.png`, import.meta.url), png);
}
mkdirSync(new URL('../src/assets/', import.meta.url), { recursive: true });
writePng('hud-mascot', pixels.map(row => row.map(c => palette[c])));
const scenes = activities.flatMap(([id]) => drawStage(id));
writePng('activity-scenes', scenes.map(row => row.map(hex => Buffer.from(hex + 'ff', 'hex'))));
