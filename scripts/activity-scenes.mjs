// One 96×42 stage per activity. The 28×16 actor stands on the baseline y=36.
// Coordinates are snapped to whole source pixels. No browser-side drawing.
export function drawStage(id) {
  const w = 96, h = 42;
  const img = Array.from({ length: h }, () => Array(w));
  const box = (x, y, width, height, color) => {
    for (let j = Math.max(0, y); j < Math.min(h, y + height); j++) {
      img[j].fill(color, Math.max(0, x), Math.max(0, x + width));
    }
  };
  function disk(x, y, r, color) {
    for (let i = -r; i <= r; i++) {
      const b = Math.round(Math.sqrt(r * (r + 0.45) - i * i));
      box(x - b, y + i, b * 2 + 1, 1, color);
    }
  }
  const sky = (...tones) => tones.forEach((c, i) => box(0, i * 7, w, h, c));
  const cloud = (x, y, c, edge) => {
    box(x + 4, y, 10, 3, c);
    box(x + 9, y - 2, 7, 4, c);
    box(x + 15, y + 1, 5, 2, c);
    box(x, y + 3, 24, 1, edge);
    box(x + 2, y + 2, 19, 1, c);
    box(x + 20, y + 5, 7, 1, edge);
  };
  const stars = (color, sparkle) => {
    for (let i = 0; i < 43; i++) {
      const x = (11 + 43 * i) % w, y = (i * i + i * 3 + 3) % 27;
      box(x, y, 1, 1, color);
      if (i % 13 === 0) {
        box(x - 1, y, 3, 1, sparkle);
        box(x, y - 1, 1, 3, sparkle);
      }
    }
  };
  function skyline(heights, base, lit, rim) {
    heights.forEach((y, i) => {
      const x = i * 8;
      box(x, y, 8, 42, base);
      box(x, y, 7, 1, rim);
      box(x + 1, y - 2, 3, 2, base);
      if (i % 3 === 1) box(x + 5, y - 6, 1, 6, base);
      for (let j = 1; j < 7; j += 2) {
        for (let k = y + 2; k < 36; k += 3) {
          if ((k + j * 11 + i) % 5 < 2) box(x + j, k, 1, 2, lit);
        }
      }
    });
  }
  function base(edge, mid, shade) {
    box(0, 35, w, 1, edge);
    box(0, 36, w, 2, mid);
    box(0, 38, w, 4, shade);
    for (let x = -2; x < w; x += 13) {
      box(x, 36, 1, 2, shade);
      box(x + 1, 36, 5, 1, edge);
      box(x + 6, 39, 6, 1, mid);
    }
    box(33, 36, 30, 1, shade);
    box(38, 37, 20, 1, shade);
  }
  const ink = '192037';
  switch (id) {
    case 'balanced':
      // A cool early morning above the railway.
      sky('487acf','609ceb','81c7f9','b1e7fd','a2d7f5');
      disk(70, 12, 7, 'ffe5a1');
      disk(70, 12, 5, 'fff8cf');
      cloud(3, 9, 'eef7ff','c3e5ff');
      cloud(59, 15, 'ffefe2','ffdbbb');
      skyline([18,24,21,26,29,24,26,29,22,20,15,21], '45689f','e0eaff','789bc8');
      skyline([30,26,32,34,37,36,36,35,33,27,31,25], '26456e','76bdcd','527a9a');
      box(0, 30, w, 1, '6e96b5');
      for (let x = 5; x < w; x += 14) box(x, 30, 1, 5, '21324e');
      base('8dd7ef','33528b',ink);
      break;
    case 'freedom':
      // A copper sky with a path through the clouds.
      sky('934074','c95068','ee765b','ff9a60','ffc06d','ffde96');
      disk(72, 16, 11, 'ffdc82');
      disk(72, 16, 9, 'fff2ae');
      cloud(-5, 11, 'ffcd9d','ff9a86');
      cloud(57, 17, 'ffeab7','ffb074');
      cloud(79, 22, 'ffdda2','eb755d');
      cloud(11, 32, 'fff3cc','ffbb85');
      for (let x = 0; x < w; x += 6) {
        disk(x, 43 - Math.round(6 * Math.cos(x / 13)), 6, 'fdc490');
        disk(x, 45 - Math.round(5 * Math.cos(x / 13)), 5, 'cf6165');
      }
      for (const [x,y,len] of [[4,22,15],[17,24,11],[12,30,19],[38,12,6],[75,33,14]]) box(x,y,len,1,'ffe098');
      break;
    case 'eco':
      sky('52bcba','7cd7ba','bde9bb','d4edab');
      cloud(28, 7, 'ffffd9','beecc9');
      disk(71, 11, 6, 'fff5b3');
      for (let x = 0; x < w; x += 2) {
        box(x, 22 + Math.round(Math.sin(x / 9) * 4), 2, 20, '6dbc8d');
        box(x, 28 - Math.round(Math.sin(x / 10) * 3), 2, 20, '3a906e');
      }
      for (const [x, y] of [[8,14],[22,23],[83,20],[95,10]]) {
        box(x-1, y, 3, 20, '4c4145');
        for (const [dx,dy,r] of [[-5,2,5],[5,3,5],[0,-2,7]]) {
          disk(x+dx,y+dy+2,r,'20665b');
          disk(x+dx,y+dy,r,'53ab5b');
          disk(x+dx-1,y+dy-2,r-2,'9bd859');
        }
        box(x-4,y-1,2,2,'ffe486');
        box(x+4,y+2,2,2,'ff9d6a');
      }
      base('bdec7d','63b95b','285e50');
      for (const x of [4,7,16,25,28,68,75,82,91]) {
        const y = 30 + x % 4;
        box(x,y,1,35-y,'bdec7d');
        box(x-1,y,3,1,x%2?'ffb6bb':'fff39e');
        box(x,y-1,1,2,'fff4da');
      }
      break;
    case 'ultra':
      sky('141c49','252c66','34377c','5553a0','7567b1');
      stars('8490eb','e1e7ff');
      disk(73, 10, 6, 'fff4bf');
      disk(75, 8, 5, '252c66');
      skyline([20,23,29,25,34,37,37,34,29,21,27,19], '262655','a39dda','444588');
      for (let x = 0; x < w; x += 2) {
        box(x, 35 - Math.max(0, 14 - Math.abs(x - 8), 13 - Math.abs(x - 92)), 2, 23, '191e3d');
      }
      for (const x of [6,89]) box(x,29,3,4,'ffc279');
      base('8085ce','4c5196',ink);
      break;
    case 'game':
      sky('48245b','803357','c34955','f76a4d','ffb45e');
      disk(24,18,10,'ffb554');
      for (const y of [16,20,23,25]) box(12,y,24,1,'e65748');
      skyline([13,24,26,28,31,29,26,32,27,20,18,11], '432743','f47b58','a64552');
      for (const x of [1,11,79,89]) {
        const y = x === 1 || x === 89 ? 19 : 27;
        box(x,y,9,18,ink);
        box(x+1,y+1,7,6,'924951');
        box(x+1,y+1,7,1,'ff9262');
        for(let j=0;j<5;j++) box(x+2+j,y+2+j,1,1,'582f44');
      }
      for(const x of [68,75]) {
        for(let j=0;j<4;j++) {
          box(x+j,24+j,2,1,'ffc777');
          box(x+j,30-j,2,1,'ffc777');
        }
      }
      base('ffbc6b','95434a',ink);
      break;
    case 'render':
      sky('221c53','37307a','5640a2','7252c4','493583');
      stars('8c7eda','7fddff');
      for (let j = 0; j < 17; j++) {
        for (let x = -90; x <= 90; x += 15) box(48 + Math.round(x * (j + 8) / 20),25 + j,1,1,'9877de');
      }
      for (const y of [25,28,33,40]) box(0,y,96,1,'8064d6');
      for (const [x,y,r] of [[15,18,10],[77,13,7],[88,25,5],[30,9,4]]) {
        for(let i=-r; i<r; i++) {
          const slope=Math.floor(Math.abs(i)/2);
          box(x+i,y+slope,1,r,i<0?'7256d2':'553cae');
          box(x+i,y+slope,1,r-2*slope,'c2afff');
          box(x+i,y+slope,1,1,'bcecff');
        }
      }
      break;
    case 'edit':
      sky('341e42','623464','a35076','d66e85','70345c');
      for (const x of [4,69]) {
        box(x,4,23,21,ink);
        box(x+2,6,19,10,'845080');
        disk(x+15,9,2,'ffd495');
        for(let k=0;k<19;k++) {
          const y=Math.max(0, 7-Math.abs(k-5), 5-Math.abs(k-14));
          box(x+k+2,16-y,1,y,'ce7192');
        }
        box(x+2,17,9,2,'fa9da5');
        box(x+12,17,7,2,'a88ee9');
        box(x+4,20,16,2,'61d0c0');
        box(x+14,16,1,7,'fffcee');
        box(x+10,25,3,6,ink);
        box(x+6,29,11,1,ink);
      }
      for(let x=31;x<66;x+=2) {
        const a = Math.round(3 + 2 * Math.sin(3*x) + Math.cos(x));
        box(x,10-a,1,a*2,'ffb0bd');
      }
      box(0,30,w,7,'442547');
      base('ff9baf','a95072','311e40');
      break;
    case 'video':
      sky('162443');
      box(12,3,72,27,'73e6df');
      box(13,4,70,25,'234479');
      for(let i=0;i<20;i++)box(14+i*23%68,5+(i*13)%18,1,1,'94cfed');
      disk(57,15,9,'479bce');
      disk(56,13,7,'68ded3');
      for(let i=0;i<32;i++)box(41+i,19-Math.floor(i/4),1,2,'fff0b9');
      for (let x=0; x<96; x+=4) {
        if(x>=14 && x<82)continue;
        box(x,0,4,34,x%8?'215575':'1a3d64');
        box(x,0,1,34,'42839a');
      }
      for(let x=0;x<w;x+=10) {
        box(x+1,34,8,8,'23547e');box(x+2,33,6,1,'51afbb');
        box(x+1,39,8,3,ink);
      }
      break;
  }
  return img;
}
