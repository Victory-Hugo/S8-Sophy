import { isRow, rows, type Row } from "./engine"

// The Rust report already contains every distance and per-lag statistic.
// The offset labels the first entry in a paged vector. Lag zero is explicit.
export function lagRows(chain: Row, offset: number): Row[] {
  const pairs = Array.isArray(chain.lag_pairs) ? chain.lag_pairs : []
  const squares = Array.isArray(chain.lag_squares) ? chain.lag_squares : []
  const rho = Array.isArray(chain.rho) ? chain.rho : []
  return Array.from({ length: Math.max(pairs.length, squares.length, rho.length) }, (_, i) => ({
    chain: chain.chain,
    lag: offset + i,
    pairs: pairs[i],
    lag_squares: squares[i],
    rho: rho[i],
    cutoff: chain.cutoff,
    reason: chain.reason,
  }))
}
export function distanceRows(chain: Row): Row[] {
  return rows(chain.distance_trace).map((record) => {
    const source = isRow(record.source) ? record.source : {}
    return {
      chain: chain.chain,
      index: source.index,
      state: source.state,
      symmetric_rf: record.symmetric_rf,
      x_one_sided_rf: record.x_one_sided_rf,
    }
  })
}
