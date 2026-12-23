/** A prompt stays with its replies until the next prompt. History pages
 * may start with replies whose prompt hasn't been loaded yet. */
export function chatTurns<T>(messages: readonly T[], isPrompt: (message: T) => boolean): T[][] {
  const turns: T[][] = []
  for (const row of messages) {
    if (!turns.length || isPrompt(row)) turns.push([])
    turns[turns.length - 1].push(row)
  }
  return turns
}
