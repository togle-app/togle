/** A file's whole text as a change that added it. */
export const addedLines = (text: string): string => text.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n').map(line => '+' + line).join('\n')

/** The key of one file's change, made from the step's key and the file's position. */
export const fileKey = (step: string, index: number): string => step + '#' + index

export const isFileKey = (key: string): boolean => /#\d+$/.test(key)
