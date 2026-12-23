/** The eight badge positions in reading order, with their cell in a 3x3 grid. */
export const POSITIONS = [
  { value: 'tl', name: 'Top left', row: 1, col: 1 },
  { value: 'tc', name: 'Top center', row: 1, col: 2 },
  { value: 'tr', name: 'Top right', row: 1, col: 3 },
  { value: 'l', name: 'Left', row: 2, col: 1 },
  { value: 'r', name: 'Right', row: 2, col: 3 },
  { value: 'bl', name: 'Bottom left', row: 3, col: 1 },
  { value: 'bc', name: 'Bottom center', row: 3, col: 2 },
  { value: 'br', name: 'Bottom right', row: 3, col: 3 },
] as const

/** Sentence-case name of a position code; an unknown code is returned as is. */
export function positionName(code: string): string {
  return POSITIONS.find((p) => p.value === code)?.name ?? code
}
