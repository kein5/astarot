// Graphite dark roles from tools/site_tokens.mjs. Signal colors come from
// node_card.rs (audio and text ports) and node_graph/catalog.rs (Speech).
export const C = {
  bg: '#1e1e20',
  rail: '#161618',
  surface: '#2b2b2d',
  border: '#808083',
  hairline: '#454547',
  text: '#fafafa',
  text2: '#c8c8ca',
  text3: '#a5a5a7',
  active: '#9ca8e1',
  voice: '#2dd4bf',
  chat: '#a78bfa',
  speech: '#34d399',
}

export type Signal = 'voice' | 'chat' | 'speech'

// Rendered with local fonts.
export const FONT = "'Noto Sans JP', 'Segoe UI', 'Yu Gothic UI', sans-serif"
