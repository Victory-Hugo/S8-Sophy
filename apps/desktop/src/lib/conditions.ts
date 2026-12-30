// Editor for the Rust trace filter grammar. Exact category spellings, date
// conversion, finite-value filtering and the row intersection belong to Rust.
export interface Condition {
  column: string
  mode: "range" | "set"
  lower: string
  upper: string
  values: string
}
export function newCondition(column: string, categorical = false): Condition {
  return { column, mode: categorical ? "set" : "range", lower: "", upper: "", values: "" }
}

// A list preserves the order and repeated columns of an existing CLI filter.
export function readConditions(expression: string): Condition[] {
  if (!expression) return []
  return expression.split(";").map((part) => {
    const split = part.indexOf("=")
    if (split <= 0) throw Error("Use column=lower..upper or column=value|value for each condition.")
    const column = part.slice(0, split)
    const body = part.slice(split + 1)
    const range = body.indexOf("..")
    return range < 0
      ? { ...newCondition(column, true), values: body.replaceAll("|", "\n") }
      : { ...newCondition(column), lower: body.slice(0, range), upper: body.slice(range + 2) }
  })
}

export function categoryValues(text: string) {
  return text.split(/\r?\n|\|/).filter((value) => value !== "")
}

export function writeCondition(rule: Condition) {
  const body =
    rule.mode === "range"
      ? rule.lower.trim() + ".." + rule.upper.trim()
      : categoryValues(rule.values).join("|")
  return rule.column + "=" + body
}

const numeric = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/
const date = /^\d+-\d{1,2}-\d{1,2}$/
export function conditionProblem(rule: Condition) {
  if (!rule.column || /[;=]/.test(rule.column)) return "This trace name cannot be used in a filter."
  if (rule.mode === "set") {
    if (!categoryValues(rule.values).length) return "Select or enter at least one category."
    if (rule.values.includes(";") || rule.values.includes(".."))
      return "A category cannot contain a semicolon or two consecutive dots."
  } else {
    const lower = rule.lower.trim()
    const upper = rule.upper.trim()
    if (lower.endsWith(".")) return "Complete the lower decimal, for example 1.0."
    for (const value of [lower, upper])
      if (value && !date.test(value) && !(numeric.test(value) && Number.isFinite(Number(value))))
        return "Use a number or a date in YYYY-MM-DD format."
    if (lower && upper && Number(lower) > Number(upper)) return "The lower bound exceeds the upper bound."
  }
  return ""
}
