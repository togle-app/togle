// The Android icon as vector drawings, made from the shapes in build/icon.svg.
// Android cuts its own outline, so the tile fills the background and has no corners here.
const HEAD = '<?xml version="1.0" encoding="utf-8"?>\n<!-- Made from build/icon.svg by npm run icons. -->\n'

// The tile of 928 units becomes the 72 of 108 dp that a phone shows at most.
const SHOWN = 72 / 108

function shapes(svg) {
  const attributes = text => Object.fromEntries([...text.matchAll(/([\w-]+)="([^"]*)"/g)]
    .map(([, name, value]) => [name, value !== '' && Number.isFinite(Number(value)) ? Number(value) : value]))
  const found = [...svg.matchAll(/<(rect|circle|path|ellipse|line|poly\w+)\s([^>]*)>/g)]
  const [tile, stem, bar, dot] = found.map(([, , text]) => attributes(text))
  const middle = shape => shape.y + shape.height / 2
  if (found.map(([, kind]) => kind).join() !== 'rect,rect,rect,circle' || middle(bar) !== dot.cy || bar.rx * 2 !== bar.height) {
    throw new Error('scripts/android-icon.cjs expects a tile, a stem, a bar and a dot at the end of the bar in build/icon.svg.')
  }
  const colors = [...svg.matchAll(/stop-color="(#\w+)"/g)].map(match => match[1])
  return { tile, stem, bar, dot, gradient: { ...attributes(/<linearGradient\s([^>]*)>/.exec(svg)[1]), colors } }
}

const rounded = ({ x, y, width, height, rx }) =>
  `M${x + rx},${y}h${width - 2 * rx}a${rx},${rx} 0 0 1 ${rx},${rx}v${height - 2 * rx}a${rx},${rx} 0 0 1 ${-rx},${rx}` +
  `h${2 * rx - width}a${rx},${rx} 0 0 1 ${-rx},${-rx}v${2 * rx - height}a${rx},${rx} 0 0 1 ${rx},${-rx}z`
const circle = ({ cx, cy, r }) => `M${cx - r},${cy}a${r},${r} 0 1 0 ${2 * r},0a${r},${r} 0 1 0 ${-2 * r},0z`

// Themed icons have one color. A gap keeps the dot apart from the bar.
function barBeforeDot({ x, y, height, rx }, dot) {
  const gap = dot.r + 24
  const end = Math.round((dot.cx - Math.sqrt(gap ** 2 - (height / 2) ** 2)) * 100) / 100
  return `M${x + rx},${y}H${end}A${gap},${gap} 0 0 0 ${end},${y + height}H${x + rx}a${rx},${rx} 0 0 1 0,${-height}z`
}

exports.androidIcon = svg => {
  const { tile, stem, bar, dot, gradient } = shapes(svg)
  const size = tile.width / SHOWN
  const [left, top] = [(size - tile.width) / 2 - tile.x, (size - tile.height) / 2 - tile.y]
  const vector = (content, names = '') => HEAD + `<vector xmlns:android="http://schemas.android.com/apk/res/android"${names}
    android:width="108dp" android:height="108dp"
    android:viewportWidth="${size}" android:viewportHeight="${size}">
${content}</vector>
`
  const mark = paths => vector(`    <group android:translateX="${left}" android:translateY="${top}">
${paths.map(([color, data]) => `        <path android:fillColor="${color}" android:pathData="${data}" />\n`).join('')}    </group>
`)
  return {
    'drawable/ic_launcher_background.xml': vector(`    <path android:pathData="M0,0h${size}v${size}h${-size}z">
        <aapt:attr name="android:fillColor">
            <gradient android:type="linear" android:startColor="${gradient.colors[0]}" android:endColor="${gradient.colors[1]}"
                android:startX="${gradient.x1 + left}" android:startY="${gradient.y1 + top}"
                android:endX="${gradient.x2 + left}" android:endY="${gradient.y2 + top}" />
        </aapt:attr>
    </path>
`, '\n    xmlns:aapt="http://schemas.android.com/aapt"'),
    'drawable/ic_launcher_foreground.xml': mark([
      [stem.fill, rounded(stem)], [bar.fill, rounded(bar)], [dot.fill, circle(dot)]
    ]),
    'drawable/ic_launcher_monochrome.xml': mark([rounded(stem), barBeforeDot(bar, dot), circle(dot)].map(data => ['#FFFFFF', data]))
  }
}
