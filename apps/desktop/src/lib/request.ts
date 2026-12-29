import { isRow, type Catalog, type Row, type Task } from "./engine"

export function taskJson(task: Task) {
  // CLI configs carry state anchors as exact numeric literals. The IPC format
  // additionally accepts quoted i128 states, including values beyond 2^53.
  return JSON.stringify(task, null, 2).replace(
    /^( +"states": )"(-?\d+)"$/gm,
    (_, key, digits) => key + BigInt(digits).toString(),
  )
}
export function readRequest(source: string, catalog: Catalog): Row {
  // Quoting only state literals, outside JSON strings, avoids rounding i128
  // anchors before the engine can decode the v0 or v1 configuration.
  const canonical = source.replace(
    /("states"\s*:\s*)(-?\d+)(?=\s*[,}])|"(?:[^"\\]|\\.)*"/g,
    (token, key, digits) => (key && !Number.isSafeInteger(Number(digits)) ? key + '"' + digits + '"' : token),
  )
  const task: unknown = JSON.parse(canonical, (_, value) => {
    if (
      typeof value === "number" &&
      (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))
    ) {
      throw Error("This request contains a number outside the safe JSON range.")
    }
    return value
  })
  if (!isRow(task)) throw Error("Supply one JSON request object.")
  // Never dispatch pasted file destinations. The session independently strips
  // them as part of its preview mode, including every auxiliary output.
  delete task.output
  if (isRow(task.options)) {
    for (const name of catalog.outputs) delete task.options[name]
  }
  return task
}
