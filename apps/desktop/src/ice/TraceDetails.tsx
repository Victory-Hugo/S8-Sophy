import type { ReactNode } from "react"
import { jumpPanelEdge, usePanelScroll, useTracerUI, setTracerUI } from "./TraceLayout"
import { ChevronLeft, Info, TriangleAlert } from "lucide-react"
import { chainColor } from "./traceAxis"
import {
  bracketUnit,
  burnText,
  chainTitle,
  exact,
  interval,
  pretty,
  type Chain,
  type Snapshot,
} from "./traceModel"

function Metric({
  id,
  label,
  value,
  info,
  children,
}: {
  id: string
  label: string
  value: unknown
  info: string
  children: ReactNode
}) {
  const message = label + " · " + exact(value) + " · " + info
  return (
    <div tabIndex={0} title={message} aria-label={message} data-metric={id}>
      <dt>{label}</dt>
      <dd id={id} data-value={exact(value)} data-long={typeof children === "string" && children.length > 19}>
        {children}
      </dd>
    </div>
  )
}

function Methods({ snapshot }: { snapshot: Snapshot }) {
  const { summary: s, diagnostics: d, chains } = snapshot
  return (
    <div className="ice-methods" tabIndex={0}>
      <p>{pretty(s.count)} valid samples</p>
      <p>{s.ess_method}</p>
      {s.ess_reason && <p>{s.ess_reason}</p>}
      <p>{s.rhat_method}</p>
      {s.rhat_reason && <p>{s.rhat_reason}</p>}
      {d && (
        <>
          <p>
            Bulk ESS {pretty(d.ess_bulk)} · Tail ESS {pretty(d.ess_tail)}
          </p>
          <p>
            Mean ESS {pretty(d.ess_mean)} · MCSE {pretty(d.mcse_mean)}
          </p>
          <p>
            Rank R-hat {pretty(d.rhat_rank)} · Folded R-hat {pretty(d.rhat_folded)}
          </p>
          <p>Split length {pretty(d.split_length)}</p>
          {d.used?.map((n, i) => (
            <p key={i}>
              Chain {chains[i]?.slot ?? i + 1} · {pretty(n)} used · {pretty(d.discarded?.[i])} discarded
              <br />
              States {exact(d.state_ranges?.[i])}
            </p>
          ))}
        </>
      )}
      {chains.some((c) => c.chain !== c.slot) && (
        <p>{chains.map((c) => "Input " + c.chain + " → Chain " + c.slot).join(" · ")}</p>
      )}
      {s.warnings?.map((v, i) => (
        <p key={i} className="sp-warning">
          ! {v}
        </p>
      ))}
    </div>
  )
}

export function TraceSummary({
  snapshot,
  empty,
  extended = false,
}: {
  snapshot?: Snapshot
  empty: ReactNode
  extended?: boolean
}) {
  const details = useTracerUI((s) => s.methods)
  const s = snapshot?.summary,
    diagnostics = snapshot?.diagnostics
  const warn = !!s?.warnings?.length
  const unit = bracketUnit(snapshot?.unit)
  const samples = pretty(s?.count) + " valid samples"
  const measurement = [snapshot?.unit, samples].filter(Boolean).join(" · ")
  const missing = snapshot?.labels.length ? "Categorical parameter" : "No estimate available"
  const rhat = [
    s?.rhat_method,
    s?.rhat_reason,
    diagnostics?.used?.length ? "Observations by chain · " + diagnostics.used.join(", ") : "",
  ]
    .filter(Boolean)
    .join("\n")
  const button = details ? "Show posterior summary" : "Methods and diagnostics"
  return (
    <article className="sp-card sp-summary">
      <div className="sp-row sp-between">
        <h2>
          {details && s
            ? "Methods and diagnostics"
            : !extended && snapshot && snapshot.chains.length > 1
              ? "Combined summary"
              : "Posterior summary"}
        </h2>
        {s && (
          <button
            className="sp-neutral-btn"
            title={button + (warn ? " · Review warnings" : "")}
            aria-label={button}
            aria-pressed={details}
            onClick={() => setTracerUI({ methods: !details })}
          >
            {details ? (
              <ChevronLeft className="sp-icon" />
            ) : warn ? (
              <TriangleAlert className="sp-icon sp-warning" />
            ) : (
              <Info className="sp-icon" />
            )}
          </button>
        )}
      </div>
      {!snapshot || !s ? (
        empty
      ) : details ? (
        <Methods snapshot={snapshot} />
      ) : (
        <dl className="sp-metrics">
          <Metric
            id="mean"
            label={"Mean" + unit}
            value={s.mean}
            info={s.mean == null ? missing : measurement}
          >
            {pretty(s.mean)}
          </Metric>
          {extended && (
            <>
              <Metric id="median" label="Median" value={s.median} info={measurement}>
                {pretty(s.median)}
              </Metric>
              <Metric id="sd" label="SD" value={s.sd} info={"Standard deviation · " + measurement}>
                {pretty(s.sd)}
              </Metric>
              <Metric
                id="mcse"
                label="MCSE"
                value={s.mcse}
                info={"Monte Carlo standard error · " + measurement}
              >
                {pretty(s.mcse)}
              </Metric>
            </>
          )}
          <Metric
            id="hpd"
            label={"95% HPD" + unit}
            value={s.hpd95}
            info={s.hpd95 == null ? missing : measurement}
          >
            {interval(s.hpd95)}
          </Metric>
          <Metric
            id="essValue"
            label={s.ess_method.startsWith("sum") ? "ESS · sum" : "ESS"}
            value={s.ess}
            info={[s.ess_method, s.ess_reason, samples].filter(Boolean).join("\n")}
          >
            {pretty(s.ess)}
          </Metric>
          <Metric
            id="rhatValue"
            label={s.rhat_method.includes("split") ? "Split R-hat" : "R-hat"}
            value={s.rhat}
            info={rhat}
          >
            {pretty(s.rhat)}
          </Metric>
        </dl>
      )}
    </article>
  )
}

function Cell({
  name,
  value,
  title,
}: {
  name: string
  value: number | null | [number, number]
  title?: string | null
}) {
  return (
    <td
      data-field={name}
      data-value={exact(value)}
      title={title || exact(value)}
      className={name === "ess" && value != null ? "sp-key" : undefined}
    >
      {Array.isArray(value) ? interval(value) : pretty(value)}
    </td>
  )
}
function ChainCells({ chain: c, expanded }: { chain: Chain; expanded: boolean }) {
  const v = c.workspace
  return (
    <tr data-chain={c.slot}>
      <td title={chainTitle(c)}>
        <span className="sp-dot" style={{ backgroundColor: chainColor(c.slot) }} />
        Chain {c.slot}
      </td>
      {expanded ? (
        <>
          <td>{c.file}</td>
          <td>{burnText(c.burnin)}</td>
          <Cell name="removed" value={c.removed} />
          <Cell name="thin" value={c.thin} />
          <Cell name="count" value={c.count} />
          <Cell name="missing" value={c.missing} />
          <td data-field="first_state">{v.first_retained_state ?? "—"}</td>
          <td data-field="last_state">{v.last_retained_state ?? "—"}</td>
          <td>{v.gaps}</td>
          <td>{v.restarts}</td>
          <td>{v.ess_method}</td>
          <td>
            {[v.ess_reason, v.density_reason, ...(c.warnings ?? [])].filter(Boolean).join(" · ") || "—"}
          </td>
        </>
      ) : (
        <>
          <Cell name="retained" value={c.retained} />
          <Cell name="mean" value={c.mean} />
          <Cell name="median" value={c.median} />
          <Cell name="sd" value={c.sd} />
          <Cell name="mcse" value={c.mcse} />
          <Cell name="hpd95" value={c.hpd95} />
          <Cell name="ess" value={c.ess} title={v.ess_reason || v.ess_method + " · " + exact(c.ess)} />
        </>
      )}
    </tr>
  )
}

export function TraceDetails({
  open,
  snapshot,
  empty,
  samplingOnly = false,
}: {
  samplingOnly?: boolean
  open: boolean
  snapshot?: Snapshot
  empty: ReactNode
}) {
  const expanded = useTracerUI((s) => s.sampling) || samplingOnly
  const { ref, onScroll } = usePanelScroll(expanded ? "chain-sampling" : "chain-stats", open && !!snapshot)
  const unit = bracketUnit(snapshot?.unit)
  const fields = expanded
    ? [
        "Chain",
        "Source",
        "Burn-in",
        "Removed",
        "Thin",
        "Valid",
        "Missing",
        "First state",
        "Last state",
        "Gaps",
        "Restarts",
        "ESS method",
        "Warnings",
      ]
    : ["Chain", "Samples", "Mean", "Median", "SD", "MCSE", "95% HPD" + unit, "ESS"]
  const missing = snapshot?.chains.some((c) => c.count !== c.retained)
  return (
    <div className="sp-more" id="more" aria-hidden={!open} inert={!open}>
      <section className="sp-card sp-detail">
        <div className="sp-row sp-between">
          <div className="sp-row">
            <h2>{expanded ? "Sampling details" : "Chain statistics"}</h2>
            {!samplingOnly && (
              <button
                className="ice-text-button"
                aria-pressed={expanded}
                onClick={() => setTracerUI({ sampling: !expanded })}
              >
                {expanded ? "Estimates" : "Sampling"}
              </button>
            )}
          </div>
          {snapshot && (
            <span id="retained" className="sp-hint">
              {pretty(snapshot.summary.count)} {missing ? "valid" : "retained"} samples
            </span>
          )}
        </div>
        {snapshot ? (
          <div
            key={String(expanded)}
            ref={ref}
            onScroll={onScroll}
            onKeyDown={jumpPanelEdge}
            className="sp-scroller"
            role="region"
            aria-label="Retained draws by chain"
            tabIndex={0}
          >
            <table className="sp-table" data-single={snapshot.chains.length === 1}>
              <thead>
                <tr>
                  {fields.map((f) => (
                    <th scope="col" key={f}>
                      {f}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody id="rows">
                {snapshot.chains.map((chain) => (
                  <ChainCells key={chain.slot} chain={chain} expanded={expanded} />
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          empty
        )}
      </section>
    </div>
  )
}
