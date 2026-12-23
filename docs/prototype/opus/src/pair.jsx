import { useMemo } from 'react'

/** A drawing of a pairing code. It holds no data. */
export function Code({ size = 120 }) {
  const cells = useMemo(() => {
    const n = 25
    const out = []
    let seed = 7
    const corner = (x, y) => (x < 8 && y < 8) || (x > n - 9 && y < 8) || (x < 8 && y > n - 9)
    for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
      seed = (seed * 1103515245 + 12345) & 0x7fffffff
      if (!corner(x, y) && (seed >> 16) % 100 < 47) out.push([x, y])
    }
    return out
  }, [])
  const eye = (x, y) => <g key={x + '-' + y} transform={`translate(${x} ${y})`}><path fillRule="evenodd" d="M0 0h7v7H0zM1 1v5h5V1z" /><path d="M2 2h3v3H2z" /></g>
  return (
    <svg className="code" width={size} height={size} viewBox="-2 -2 29 29" role="img" aria-label="Sample pairing code">
      <rect x="-2" y="-2" width="29" height="29" rx="2.5" fill="#fff" />
      <g fill="#10131a">{cells.map(([x, y]) => <path key={x + ',' + y} d={`M${x} ${y}h1v1h-1z`} />)}{eye(0, 0)}{eye(18, 0)}{eye(0, 18)}</g>
    </svg>
  )
}
