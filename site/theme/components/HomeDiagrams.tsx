import { useState } from 'react'
import styles from './Home.module.css'

export type Lang = 'ja' | 'en'

type FlowNodeId =
  | 'mic'
  | 'asrOut'
  | 'textIn'
  | 'translateOut'
  | 'tts'
  | 'rvc'
  | 'chatbox'
  | 'virtualMic'
  | 'speaker'
  | 'asrIn'
  | 'ocr'
  | 'translateIn'
  | 'subtitles'

const FLOW_EDGES: Array<{ id: string; from: FlowNodeId; to: FlowNodeId }> = [
  { id: 'mic-asrOut', from: 'mic', to: 'asrOut' },
  { id: 'asrOut-translateOut', from: 'asrOut', to: 'translateOut' },
  { id: 'textIn-translateOut', from: 'textIn', to: 'translateOut' },
  { id: 'translateOut-chatbox', from: 'translateOut', to: 'chatbox' },
  { id: 'translateOut-tts', from: 'translateOut', to: 'tts' },
  { id: 'tts-virtualMic', from: 'tts', to: 'virtualMic' },
  { id: 'mic-rvc', from: 'mic', to: 'rvc' },
  { id: 'rvc-virtualMic', from: 'rvc', to: 'virtualMic' },
  { id: 'speaker-asrIn', from: 'speaker', to: 'asrIn' },
  { id: 'asrIn-translateIn', from: 'asrIn', to: 'translateIn' },
  { id: 'ocr-translateIn', from: 'ocr', to: 'translateIn' },
  { id: 'translateIn-subtitles', from: 'translateIn', to: 'subtitles' },
]

function connectedTo(active: FlowNodeId | null) {
  if (!active) return { nodes: null, edges: null }
  const nodes = new Set<FlowNodeId>([active])
  const edges = new Set<string>()
  for (const edge of FLOW_EDGES) {
    if (edge.from === active || edge.to === active) {
      edges.add(edge.id)
      nodes.add(edge.from)
      nodes.add(edge.to)
    }
  }
  return { nodes, edges }
}

const FLOW_COPY = {
  ja: {
    aria: 'ASTAROT 0.11.0 既定ワークフローの構成図',
    outgoing: '自分から相手へ（送信・読み上げ・声の変換）',
    incoming: '相手から自分へ（字幕・翻訳・画面の読み取り）',
    micKicker: '音声入力',
    micTitle: 'マイク',
    asrOutTitle: '音声認識（ASR）',
    textKicker: '小窓・パネル',
    textTitle: 'テキスト入力',
    translateKicker: 'ローカル / API',
    translateTitle: '翻訳',
    ttsKicker: 'speech.cpp・VOICEVOX',
    ttsTitle: '読み上げ（TTS）',
    rvcKicker: 'ボイスチェンジャー',
    rvcTitle: '声の変換（RVC）',
    chatKicker: '文字の出力',
    chatTitle: 'VRChatチャット・ログ',
    chatSub: 'OSC / SRT・TXT保存',
    vmicKicker: '音声の出力',
    vmicTitle: '仮想マイク',
    vmicSub: 'VRChat・Discord通話へ',
    speakerKicker: '相手の声',
    speakerTitle: 'スピーカー聞き取り',
    asrInTitle: '音声認識（ASR）',
    ocrTitle: 'チャット読み取り（OCR）',
    rxKicker: '受信側',
    rxTitle: '翻訳',
    subKicker: '字幕・表示',
    subTitle: '字幕オーバーレイ',
    subSub: 'VR・デスクトップ・OBS',
  },
  en: {
    aria: 'ASTAROT 0.11.0 default workflow diagram',
    outgoing: 'From you to others (chat, speech and voice conversion)',
    incoming: 'From others to you (captions, translation and chat reading)',
    micKicker: 'Audio input',
    micTitle: 'Microphone',
    asrOutTitle: 'Speech (ASR)',
    textKicker: 'Quick Chat / panel',
    textTitle: 'Text input',
    translateKicker: 'Local / API',
    translateTitle: 'Translation',
    ttsKicker: 'speech.cpp · VOICEVOX',
    ttsTitle: 'Speech (TTS)',
    rvcKicker: 'Voice changer',
    rvcTitle: 'Voice (RVC)',
    chatKicker: 'Text output',
    chatTitle: 'VRChat chat & log',
    chatSub: 'OSC / SRT & TXT files',
    vmicKicker: 'Audio output',
    vmicTitle: 'Virtual mic',
    vmicSub: 'VRChat & voice calls',
    speakerKicker: 'Other voices',
    speakerTitle: 'Speaker audio',
    asrInTitle: 'Speech (ASR)',
    ocrTitle: 'Chat reading (OCR)',
    rxKicker: 'Incoming',
    rxTitle: 'Translation',
    subKicker: 'Captions',
    subTitle: 'Caption overlay',
    subSub: 'VR · Desktop · OBS',
  },
} as const

export function NodeFlowDiagram({ lang }: { lang: Lang }) {
  const [active, setActive] = useState<FlowNodeId | null>(null)
  const copy = FLOW_COPY[lang]
  const { nodes, edges } = connectedTo(active)

  const nodeClass = (id: FlowNodeId, focal = false) => {
    const classes = [styles.flowNode]
    if (focal) classes.push(styles.flowNodeFocal)
    if (active === id) classes.push(styles.flowNodeActive)
    else if (nodes && !nodes.has(id)) classes.push(styles.flowNodeDim)
    else if (nodes && nodes.has(id)) classes.push(styles.flowNodeLinked)
    return classes.join(' ')
  }

  const edgeClass = (id: string, kind: 'voice' | 'text' | 'speech') => {
    const classes = [styles.flowWire, styles[`wire_${kind}`]]
    if (edges) {
      if (edges.has(id)) classes.push(styles.flowWireHot)
      else classes.push(styles.flowWireDim)
    }
    return classes.join(' ')
  }

  const bind = (id: FlowNodeId) => ({
    tabIndex: 0,
    role: 'group' as const,
    onMouseEnter: () => setActive(id),
    onMouseLeave: () => setActive((cur) => (cur === id ? null : cur)),
    onFocus: () => setActive(id),
    onBlur: () => setActive((cur) => (cur === id ? null : cur)),
  })

  return (
    <svg
      className={styles.flowSvg}
      viewBox="0 0 1136 420"
      role="img"
      aria-label={copy.aria}
    >
      <defs>
        <pattern id="home-dotgrid" width="24" height="24" patternUnits="userSpaceOnUse">
          <circle cx="12" cy="12" r="1" fill="var(--h-grid-dot)" />
        </pattern>
        <marker id="home-ar-voice" viewBox="0 0 8 8" refX="6.5" refY="4" markerWidth="5" markerHeight="5" orient="auto">
          <path d="M0,0 L8,4 L0,8 z" fill="var(--h-wire-voice)" />
        </marker>
        <marker id="home-ar-text" viewBox="0 0 8 8" refX="6.5" refY="4" markerWidth="5" markerHeight="5" orient="auto">
          <path d="M0,0 L8,4 L0,8 z" fill="var(--h-wire-text)" />
        </marker>
        <marker id="home-ar-speech" viewBox="0 0 8 8" refX="6.5" refY="4" markerWidth="5" markerHeight="5" orient="auto">
          <path d="M0,0 L8,4 L0,8 z" fill="var(--h-wire-speech)" />
        </marker>
      </defs>

      <rect width="1136" height="420" fill="url(#home-dotgrid)" />

      <text x="24" y="34" className={styles.bandTitle}>{copy.outgoing}</text>
      <line x1="24" y1="262" x2="1112" y2="262" stroke="var(--h-border)" strokeDasharray="4 4" />
      <text x="24" y="290" className={styles.bandTitle}>{copy.incoming}</text>

      {/* Outgoing wires */}
      <path d="M 194 92 L 250 92" className={edgeClass('mic-asrOut', 'voice')} markerEnd="url(#home-ar-voice)" />
      <path d="M 432 92 C 460 92, 460 124, 488 124" className={edgeClass('asrOut-translateOut', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 432 162 C 460 162, 460 134, 488 134" className={edgeClass('textIn-translateOut', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 664 120 C 740 120, 790 88, 916 88" className={edgeClass('translateOut-chatbox', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 664 134 C 684 134, 684 156, 704 156" className={edgeClass('translateOut-tts', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 886 156 C 902 156, 902 182, 916 182" className={edgeClass('tts-virtualMic', 'speech')} strokeDasharray="5 3" markerEnd="url(#home-ar-speech)" />
      <path d="M 110 124 L 110 220 L 702 220" className={edgeClass('mic-rvc', 'voice')} markerEnd="url(#home-ar-voice)" />
      <path d="M 886 220 C 902 220, 902 194, 916 194" className={edgeClass('rvc-virtualMic', 'voice')} markerEnd="url(#home-ar-voice)" />

      {/* Subtle traveling signal pulses (paused under prefers-reduced-motion) */}
      <path d="M 194 92 L 250 92" className={`${styles.flowPulse} ${styles.pulseDelay0}`} pathLength={100} />
      <path d="M 664 120 C 740 120, 790 88, 916 88" className={`${styles.flowPulse} ${styles.pulseDelay1}`} pathLength={100} />
      <path d="M 664 356 L 916 356" className={`${styles.flowPulse} ${styles.pulseDelay2}`} pathLength={100} />

      {/* Outgoing nodes */}
      <g transform="translate(24,58)" className={nodeClass('mic')} {...bind('mic')}>
        <rect width="170" height="66" rx="10" className={styles.nodeBox} />
        <rect x="12" y="15" width="36" height="36" rx="8" className={styles.nodeIconBox} />
        <path d="M30 24a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0v-6a3 3 0 0 0-3-3Zm-6 9a6 6 0 0 0 12 0m-6 6v3" className={styles.nodeIconPath} />
        <text x="58" y="30" className={styles.nodeKicker}>{copy.micKicker}</text>
        <text x="58" y="49" className={styles.nodeTitle}>{copy.micTitle}</text>
        <circle cx="170" cy="34" r="4" fill="var(--h-wire-voice)" />
      </g>

      <g transform="translate(254,58)" className={nodeClass('asrOut')} {...bind('asrOut')}>
        <rect width="178" height="66" rx="10" className={styles.nodeBox} />
        <rect x="12" y="15" width="36" height="36" rx="8" className={styles.nodeIconBox} />
        <path d="M21 33h3m3-6v12m4-9v6m4-4v2m4-5v8" className={styles.nodeIconPath} />
        <text x="58" y="30" className={styles.nodeKicker}>speech.cpp</text>
        <text x="58" y="49" className={styles.nodeTitle}>{copy.asrOutTitle}</text>
        <circle cx="0" cy="34" r="4" fill="var(--h-wire-voice)" />
        <circle cx="178" cy="34" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(254,134)" className={nodeClass('textIn')} {...bind('textIn')}>
        <rect width="178" height="54" rx="10" className={styles.nodeBox} />
        <rect x="12" y="11" width="32" height="32" rx="7" className={styles.nodeIconBox} />
        <rect x="19" y="21" width="18" height="12" rx="2" className={styles.nodeIconPath} />
        <path d="M23 25h2m3 0h2m3 0h1m-9 4h8" className={styles.nodeIconPath} />
        <text x="54" y="26" className={styles.nodeKicker}>{copy.textKicker}</text>
        <text x="54" y="42" className={styles.nodeTitleSm}>{copy.textTitle}</text>
        <circle cx="178" cy="28" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(492,94)" className={nodeClass('translateOut', true)} {...bind('translateOut')}>
        <rect width="172" height="66" rx="10" className={styles.nodeBox} />
        <rect x="12" y="15" width="36" height="36" rx="8" className={styles.nodeIconBoxFocal} />
        <text x="30" y="38" textAnchor="middle" className={styles.nodeGlyph}>あ⇄A</text>
        <text x="58" y="30" className={styles.nodeKickerAccent}>{copy.translateKicker}</text>
        <text x="58" y="49" className={styles.nodeTitle}>{copy.translateTitle}</text>
        <circle cx="0" cy="30" r="4" fill="var(--h-wire-text)" />
        <circle cx="172" cy="26" r="4" fill="var(--h-wire-text)" />
        <circle cx="172" cy="40" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(708,126)" className={nodeClass('tts')} {...bind('tts')}>
        <rect width="178" height="58" rx="10" className={styles.nodeBox} />
        <rect x="12" y="12" width="34" height="34" rx="7" className={styles.nodeIconBox} />
        <path d="M21 26v6h4l5 4V22l-5 4h-4Zm12 1a4 4 0 0 1 0 4" className={styles.nodeIconPath} />
        <text x="54" y="26" className={styles.nodeKickerSm}>{copy.ttsKicker}</text>
        <text x="54" y="44" className={styles.nodeTitleSm}>{copy.ttsTitle}</text>
        <circle cx="0" cy="30" r="4" fill="var(--h-wire-text)" />
        <circle cx="178" cy="30" r="4" fill="var(--h-wire-speech)" />
      </g>

      <g transform="translate(708,194)" className={nodeClass('rvc')} {...bind('rvc')}>
        <rect width="178" height="52" rx="10" className={styles.nodeBox} />
        <rect x="12" y="10" width="32" height="32" rx="7" className={styles.nodeIconBox} />
        <path d="M20 26c2-5 4 5 6 0s4-5 6 0 4 5 5 0" className={styles.nodeIconPath} />
        <text x="52" y="25" className={styles.nodeKickerSm}>{copy.rvcKicker}</text>
        <text x="52" y="42" className={styles.nodeTitleSm}>{copy.rvcTitle}</text>
        <circle cx="0" cy="26" r="4" fill="var(--h-wire-voice)" />
        <circle cx="178" cy="26" r="4" fill="var(--h-wire-voice)" />
      </g>

      <g transform="translate(920,56)" className={nodeClass('chatbox')} {...bind('chatbox')}>
        <rect width="192" height="66" rx="10" className={styles.nodeBoxOut} />
        <text x="16" y="26" className={styles.nodeKickerAccent}>{copy.chatKicker}</text>
        <text x="16" y="46" className={styles.nodeTitleSm}>{copy.chatTitle}</text>
        <text x="16" y="60" className={styles.nodeKickerSm}>{copy.chatSub}</text>
        <circle cx="0" cy="32" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(920,154)" className={nodeClass('virtualMic')} {...bind('virtualMic')}>
        <rect width="192" height="66" rx="10" className={styles.nodeBoxOut} />
        <text x="16" y="26" className={styles.nodeKickerAccent}>{copy.vmicKicker}</text>
        <text x="16" y="46" className={styles.nodeTitleSm}>{copy.vmicTitle}</text>
        <text x="16" y="60" className={styles.nodeKickerSm}>{copy.vmicSub}</text>
        <circle cx="0" cy="28" r="4" fill="var(--h-wire-speech)" />
        <circle cx="0" cy="40" r="4" fill="var(--h-wire-voice)" />
      </g>

      {/* Incoming wires */}
      <path d="M 194 334 L 250 334" className={edgeClass('speaker-asrIn', 'voice')} markerEnd="url(#home-ar-voice)" />
      <path d="M 432 334 C 460 334, 460 348, 488 348" className={edgeClass('asrIn-translateIn', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 432 384 C 460 384, 460 364, 488 364" className={edgeClass('ocr-translateIn', 'text')} markerEnd="url(#home-ar-text)" />
      <path d="M 664 356 L 916 356" className={edgeClass('translateIn-subtitles', 'text')} markerEnd="url(#home-ar-text)" />

      {/* Incoming nodes */}
      <g transform="translate(24,308)" className={nodeClass('speaker')} {...bind('speaker')}>
        <rect width="170" height="52" rx="10" className={styles.nodeBox} />
        <text x="16" y="23" className={styles.nodeKickerSm}>{copy.speakerKicker}</text>
        <text x="16" y="41" className={styles.nodeTitleSm}>{copy.speakerTitle}</text>
        <circle cx="170" cy="26" r="4" fill="var(--h-wire-voice)" />
      </g>

      <g transform="translate(254,308)" className={nodeClass('asrIn')} {...bind('asrIn')}>
        <rect width="178" height="46" rx="10" className={styles.nodeBox} />
        <text x="16" y="28" className={styles.nodeTitleSm}>{copy.asrInTitle}</text>
        <circle cx="0" cy="26" r="4" fill="var(--h-wire-voice)" />
        <circle cx="178" cy="26" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(254,362)" className={nodeClass('ocr')} {...bind('ocr')}>
        <rect width="178" height="44" rx="10" className={styles.nodeBox} />
        <text x="14" y="27" className={styles.nodeTitleXs}>{copy.ocrTitle}</text>
        <circle cx="178" cy="22" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(492,326)" className={nodeClass('translateIn', true)} {...bind('translateIn')}>
        <rect width="172" height="58" rx="10" className={styles.nodeBox} />
        <text x="16" y="25" className={styles.nodeKickerAccent}>{copy.rxKicker}</text>
        <text x="16" y="44" className={styles.nodeTitle}>{copy.rxTitle}</text>
        <circle cx="0" cy="22" r="4" fill="var(--h-wire-text)" />
        <circle cx="0" cy="38" r="4" fill="var(--h-wire-text)" />
        <circle cx="172" cy="30" r="4" fill="var(--h-wire-text)" />
      </g>

      <g transform="translate(920,322)" className={nodeClass('subtitles')} {...bind('subtitles')}>
        <rect width="192" height="66" rx="10" className={styles.nodeBoxOut} />
        <text x="16" y="25" className={styles.nodeKickerAccent}>{copy.subKicker}</text>
        <text x="16" y="45" className={styles.nodeTitleSm}>{copy.subTitle}</text>
        <text x="16" y="59" className={styles.nodeKickerSm}>{copy.subSub}</text>
        <circle cx="0" cy="34" r="4" fill="var(--h-wire-text)" />
      </g>
    </svg>
  )
}

export function TtsRvcDiagram({ lang }: { lang: Lang }) {
  const ja = lang === 'ja'
  return (
    <svg viewBox="0 0 360 176" className={styles.miniSvg} aria-hidden="true">
      <rect width="360" height="176" rx="6" className={styles.miniBg} />
      <rect x="10" y="24" width="72" height="44" rx="7" className={styles.miniBox} />
      <text x="46" y="43" textAnchor="middle" className={styles.miniSub}>{ja ? 'テキスト' : 'Text'}</text>
      <text x="46" y="59" textAnchor="middle" className={styles.miniLabel}>{ja ? 'ようこそ' : 'Welcome'}</text>
      <path d="M 82 46 L 112 46" className={styles.miniWireAccent} />

      <rect x="116" y="20" width="118" height="52" rx="7" className={styles.miniBox} />
      <text x="175" y="41" textAnchor="middle" className={styles.miniSubAccent}>speech.cpp · VOICEVOX</text>
      <text x="175" y="59" textAnchor="middle" className={styles.miniLabel}>{ja ? '読み上げ TTS' : 'Speech TTS'}</text>
      <path d="M 234 46 C 250 46, 250 78, 264 78" className={styles.miniWireDashed} />

      <rect x="10" y="106" width="72" height="44" rx="7" className={styles.miniBox} />
      <text x="46" y="125" textAnchor="middle" className={styles.miniSub}>{ja ? '自分の声' : 'Your mic'}</text>
      <path d="M 22 139 q 4 -8 8 0 t 8 0 t 8 0 t 8 0 t 8 0 t 8 0" className={styles.miniWave} />
      <path d="M 82 128 L 112 128" className={styles.miniWireNeutral} />

      <rect x="116" y="102" width="118" height="52" rx="7" className={styles.miniBox} />
      <text x="175" y="123" textAnchor="middle" className={styles.miniSub}>CUDA / DirectML</text>
      <text x="175" y="141" textAnchor="middle" className={styles.miniLabel}>{ja ? '声の変換 RVC' : 'Voice RVC'}</text>
      <path d="M 234 128 C 250 128, 250 96, 264 96" className={styles.miniWireNeutral} />

      <rect x="268" y="54" width="80" height="68" rx="8" className={styles.miniBoxFocal} />
      <path d="M308 70a4 4 0 0 0-4 4v7a4 4 0 0 0 8 0v-7a4 4 0 0 0-4-4Zm-8 11a8 8 0 0 0 16 0m-8 8v3" className={styles.miniIconAccent} />
      <text x="308" y="111" textAnchor="middle" className={styles.miniLabel}>{ja ? '仮想マイク' : 'Virtual mic'}</text>
    </svg>
  )
}

export function DestinationsHubDiagram({ lang }: { lang: Lang }) {
  const ja = lang === 'ja'
  return (
    <svg viewBox="0 0 360 176" className={styles.miniSvg} aria-hidden="true">
      <rect width="360" height="176" rx="6" className={styles.miniBg} />
      <rect x="14" y="60" width="82" height="56" rx="9" className={styles.miniBox} />
      <circle cx="55" cy="80" r="5.5" fill="var(--h-accent)" />
      <text x="55" y="102" textAnchor="middle" className={styles.miniLabel}>ASTAROT</text>

      <path d="M 96 76 C 122 76, 122 36, 148 36" className={styles.miniWireAccent} />
      <path d="M 96 88 L 148 88" className={styles.miniWireNeutral} />
      <path d="M 96 100 C 122 100, 122 140, 148 140" className={styles.miniWireNeutral} />

      <rect x="150" y="14" width="196" height="44" rx="8" className={styles.miniBoxFocal} />
      <rect x="160" y="24" width="24" height="24" rx="5" className={styles.miniIconTile} />
      <rect x="164" y="31" width="16" height="10" rx="2.5" className={styles.miniIconAccent} />
      <text x="192" y="33" className={styles.miniLabel}>VRChat</text>
      <rect x="288" y="21" width="50" height="16" rx="3" className={styles.miniPillBg} />
      <text x="313" y="33" textAnchor="middle" className={styles.miniPillText}>{ja ? '主な用途' : 'Main use'}</text>
      <text x="192" y="49" className={styles.miniSubAccent}>{ja ? 'OSC・手首ランチャー・Avatar Link' : 'OSC · Wrist UI · Avatar Link'}</text>

      <rect x="150" y="66" width="196" height="44" rx="8" className={styles.miniBox} />
      <rect x="160" y="76" width="24" height="24" rx="5" className={styles.miniIconTile} />
      <path d="M166 89a6 6 0 0 1 12 0v3h-2v-3a4 4 0 0 0-8 0v3h-2v-3Z" className={styles.miniIconMuted} />
      <text x="192" y="85" className={styles.miniLabel}>{ja ? '通話アプリ' : 'Voice calls'}</text>
      <text x="192" y="101" className={styles.miniSub}>{ja ? '仮想マイク・デスクトップ字幕' : 'Virtual mic · Desktop captions'}</text>

      <rect x="150" y="118" width="196" height="44" rx="8" className={styles.miniBox} />
      <rect x="160" y="128" width="24" height="24" rx="5" className={styles.miniIconTile} />
      <path d="M165 137l3 3-3 3m5 0h5" className={styles.miniIconMuted} />
      <text x="192" y="137" className={styles.miniLabel}>{ja ? '配信・外部連携' : 'Streaming & CLI'}</text>
      <text x="192" y="153" className={styles.miniSub}>{ja ? 'OBS・WebSocket・CLI操作' : 'OBS · WebSocket · CLI control'}</text>
    </svg>
  )
}

export function PluginInsertionBanner({ lang }: { lang: Lang }) {
  const ja = lang === 'ja'
  return (
    <svg viewBox="0 0 1136 84" className={styles.bannerSvg} role="img" aria-label={ja ? 'ワークフローへのプラグイン差し込み位置' : 'Where plugins fit in a workflow'}>
      <path d="M 164 42 L 222 42" className={styles.miniWireNeutral} />
      <path d="M 438 42 L 496 42" className={styles.miniWireAccent} />
      <path d="M 660 42 L 718 42" className={styles.miniWireNeutral} />
      <path d="M 934 42 L 976 42" className={styles.miniWireAccent} />
      <path d="M 438 42 L 496 42" className={`${styles.flowPulse} ${styles.pulseDelay0}`} pathLength={100} />
      <path d="M 934 42 L 976 42" className={`${styles.flowPulse} ${styles.pulseDelay1}`} pathLength={100} />

      <rect x="4" y="14" width="160" height="56" rx="8" className={styles.miniBox} />
      <text x="84" y="36" textAnchor="middle" className={styles.miniSub}>{ja ? '入力' : 'Inputs'}</text>
      <text x="84" y="55" textAnchor="middle" className={styles.bannerTitle}>{ja ? 'マイク・文字・画面' : 'Mic · Text · Screen'}</text>

      <rect x="226" y="10" width="212" height="64" rx="8" className={styles.pluginSlotBox} />
      <text x="332" y="34" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '＋ プラグイン（前処理・モデル）' : '+ Plugin (preprocess & models)'}</text>
      <text x="332" y="55" textAnchor="middle" className={styles.bannerTitle}>{ja ? '音作り・声加工・独自モデル' : 'Mic polish · FX · Custom model'}</text>

      <rect x="500" y="14" width="160" height="56" rx="8" className={styles.miniBox} />
      <text x="580" y="36" textAnchor="middle" className={styles.miniSub}>{ja ? '標準ノード' : 'Built-in nodes'}</text>
      <text x="580" y="55" textAnchor="middle" className={styles.bannerTitle}>{ja ? '認識・翻訳' : 'ASR & Translation'}</text>

      <rect x="722" y="10" width="212" height="64" rx="8" className={styles.pluginSlotBox} />
      <text x="828" y="34" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '＋ プラグイン（加工・読み上げ）' : '+ Plugin (text, TTS & resident)'}</text>
      <text x="828" y="55" textAnchor="middle" className={styles.bannerTitle}>{ja ? '言葉置換・手持ちTTS・常駐' : 'Rewrite · Your TTS · Resident'}</text>

      <rect x="980" y="14" width="152" height="56" rx="8" className={styles.miniBox} />
      <text x="1056" y="36" textAnchor="middle" className={styles.miniSub}>{ja ? '出力' : 'Outputs'}</text>
      <text x="1056" y="55" textAnchor="middle" className={styles.bannerTitle}>{ja ? 'VRC・字幕・音声' : 'VRC · Captions · Audio'}</text>
    </svg>
  )
}

export type PluginIllusId =
  | 'tts'
  | 'replace'
  | 'mic-eq'
  | 'voice-fx'
  | 'screen-region'
  | 'custom-model'
  | 'resident'

export function PluginIllustration({ id, lang }: { id: PluginIllusId; lang: Lang }) {
  const ja = lang === 'ja'
  switch (id) {
    case 'tts':
      return (
        <svg viewBox="0 0 240 100" className={styles.miniSvg} aria-hidden="true">
          <rect x="10" y="28" width="60" height="42" rx="6" className={styles.miniBox} />
          <text x="40" y="47" textAnchor="middle" className={styles.miniSub}>{ja ? '訳文' : 'Text'}</text>
          <text x="40" y="61" textAnchor="middle" className={styles.miniLabel}>Hello</text>
          <path d="M 70 49 L 94 49" className={styles.miniWireNeutral} />
          <rect x="98" y="22" width="68" height="54" rx="7" className={styles.pluginSlotBox} />
          <text x="132" y="44" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '手持ちTTS' : 'Your TTS'}</text>
          <path d="M 116 58 q 4 -7 8 0 t 8 0 t 8 0 t 8 0" className={styles.miniWaveAccent} />
          <path d="M 166 49 L 188 49" className={styles.miniWireAccent} />
          <circle cx="210" cy="49" r="18" className={styles.miniBox} />
          <path d="M202 45v8h4l5 4V41l-5 4h-4Zm13 1a4 4 0 0 1 0 6" className={styles.miniIconMuted} />
        </svg>
      )
    case 'replace':
      return (
        <svg viewBox="0 0 240 100" className={styles.miniSvg} aria-hidden="true">
          <rect x="8" y="30" width="58" height="38" rx="6" className={styles.miniBox} />
          <text x="37" y="53" textAnchor="middle" className={styles.miniLabel}>VRC</text>
          <path d="M 66 49 L 86 49" className={styles.miniWireNeutral} />
          <rect x="90" y="22" width="60" height="54" rx="7" className={styles.pluginSlotBox} />
          <text x="120" y="45" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '辞書置換' : 'Rules'}</text>
          <path d="M108 58h24m-4-4 4 4-4 4" className={styles.miniIconAccent} />
          <path d="M 150 49 L 170 49" className={styles.miniWireAccent} />
          <rect x="174" y="30" width="58" height="38" rx="6" className={styles.miniBoxFocal} />
          <text x="203" y="53" textAnchor="middle" className={styles.miniLabel}>VRChat</text>
        </svg>
      )
    case 'mic-eq':
      return (
        <svg viewBox="0 0 240 100" className={styles.miniSvg} aria-hidden="true">
          <path d="M12 50 l5-14 5 24 5-18 5 12 5-8 5 14 5-12 5 6" className={styles.miniWave} />
          <path d="M 58 50 L 78 50" className={styles.miniWireNeutral} />
          <rect x="82" y="20" width="74" height="60" rx="7" className={styles.pluginSlotBox} />
          <line x1="101" y1="32" x2="101" y2="68" className={styles.eqTrack} />
          <circle cx="101" cy="46" r="4.5" className={`${styles.eqKnob} ${styles.eqKnob1}`} />
          <line x1="119" y1="32" x2="119" y2="68" className={styles.eqTrack} />
          <circle cx="119" cy="54" r="4.5" className={`${styles.eqKnob} ${styles.eqKnob2}`} />
          <line x1="137" y1="32" x2="137" y2="68" className={styles.eqTrack} />
          <circle cx="137" cy="42" r="4.5" className={`${styles.eqKnob} ${styles.eqKnob3}`} />
          <path d="M 156 50 L 176 50" className={styles.miniWireAccent} />
          <path d="M182 50 q 7 -14 14 0 t 14 0 t 14 0 t 10 0" className={styles.miniWaveAccent} />
        </svg>
      )
    case 'voice-fx':
      return (
        <svg viewBox="0 0 240 100" className={styles.miniSvg} aria-hidden="true">
          <path d="M12 52 q 12 -18 24 0 t 24 0" className={styles.miniWave} />
          <path d="M 64 52 L 84 52" className={styles.miniWireNeutral} />
          <rect x="88" y="22" width="66" height="56" rx="7" className={styles.pluginSlotBox} />
          <text x="121" y="45" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '声の加工' : 'Voice FX'}</text>
          <text x="121" y="62" textAnchor="middle" className={styles.miniMono}>+3 st</text>
          <path d="M 154 52 L 174 52" className={styles.miniWireAccent} />
          <path d="M178 52 q 5 -16 10 0 t 10 0 t 10 0 t 10 0 t 10 0" className={styles.miniWaveAccent} />
        </svg>
      )
    case 'screen-region':
      return (
        <svg viewBox="0 0 320 100" className={styles.miniSvg} aria-hidden="true">
          <rect x="16" y="14" width="106" height="72" rx="6" className={styles.miniBox} />
          <line x1="16" y1="28" x2="122" y2="28" stroke="var(--h-border)" />
          <rect x="26" y="38" width="84" height="34" rx="4" className={styles.pluginSlotBox} />
          <line x1="34" y1="50" x2="96" y2="50" className={styles.miniWireAccent} />
          <line x1="34" y1="60" x2="78" y2="60" className={styles.miniWireNeutral} />
          <path d="M 122 54 L 154 54" className={styles.miniWireNeutral} />
          <rect x="158" y="30" width="56" height="46" rx="7" className={styles.pluginSlotBox} />
          <text x="186" y="57" textAnchor="middle" className={styles.miniLabel}>{ja ? '読取' : 'Read'}</text>
          <path d="M 214 54 L 242 54" className={styles.miniWireAccent} />
          <rect x="246" y="32" width="60" height="42" rx="6" className={styles.miniBoxFocal} />
          <text x="276" y="50" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '字幕' : 'Caption'}</text>
          <line x1="256" y1="60" x2="296" y2="60" className={styles.miniWireAccent} />
        </svg>
      )
    case 'custom-model':
      return (
        <svg viewBox="0 0 320 100" className={styles.miniSvg} aria-hidden="true">
          <rect x="18" y="32" width="66" height="38" rx="6" className={styles.miniBox} />
          <text x="51" y="55" textAnchor="middle" className={styles.miniLabel}>{ja ? '入力' : 'Input'}</text>
          <path d="M 84 51 L 112 51" className={styles.miniWireNeutral} />
          <rect x="116" y="20" width="90" height="62" rx="8" className={styles.pluginSlotBox} />
          <rect x="128" y="30" width="66" height="42" rx="5" className={styles.miniBoxFocal} />
          <text x="161" y="49" textAnchor="middle" className={styles.miniLabel}>{ja ? '独自モデル' : 'Model'}</text>
          <text x="161" y="63" textAnchor="middle" className={styles.miniSubAccent}>{ja ? 'ASR / 変換' : 'ASR / FX'}</text>
          <path d="M 206 51 L 234 51" className={styles.miniWireAccent} />
          <rect x="238" y="32" width="66" height="38" rx="6" className={styles.miniBoxFocal} />
          <text x="271" y="55" textAnchor="middle" className={styles.miniLabel}>{ja ? '出力' : 'Output'}</text>
        </svg>
      )
    case 'resident':
      return (
        <svg viewBox="0 0 320 100" className={styles.miniSvg} aria-hidden="true">
          <rect x="16" y="32" width="68" height="38" rx="6" className={styles.miniBox} />
          <text x="50" y="55" textAnchor="middle" className={styles.miniLabel}>{ja ? 'イベント' : 'Event'}</text>
          <path d="M 84 51 L 114 51" className={styles.miniWireNeutral} />
          <rect x="116" y="24" width="76" height="54" rx="8" className={styles.pluginSlotBox} />
          <circle cx="132" cy="40" r="3" fill="var(--h-accent)" />
          <text x="158" y="44" textAnchor="middle" className={styles.miniSubAccent}>{ja ? '常駐' : 'Resident'}</text>
          <text x="154" y="64" textAnchor="middle" className={styles.miniLabel}>{ja ? '自動実行' : 'Automate'}</text>
          <path d="M 192 42 C 212 42, 212 28, 232 28" className={styles.miniWireAccent} />
          <path d="M 192 60 C 212 60, 212 72, 232 72" className={styles.miniWireAccent} />
          <rect x="234" y="14" width="72" height="28" rx="5" className={styles.miniBox} />
          <text x="270" y="32" textAnchor="middle" className={styles.miniLabelSm}>{ja ? '外部通知' : 'Notify'}</text>
          <rect x="234" y="58" width="72" height="28" rx="5" className={styles.miniBox} />
          <text x="270" y="76" textAnchor="middle" className={styles.miniLabelSm}>{ja ? 'ログ連携' : 'Log sync'}</text>
        </svg>
      )
  }
}

export function OnboardingIllustration({ step, lang }: { step: 1 | 2 | 3; lang: Lang }) {
  const ja = lang === 'ja'
  if (step === 1) {
    return (
      <svg viewBox="0 0 320 108" className={styles.miniSvg} aria-hidden="true">
        <rect x="26" y="18" width="112" height="72" rx="8" className={styles.miniBox} />
        <text x="82" y="48" textAnchor="middle" className={styles.miniLabel}>Windows</text>
        <text x="82" y="68" textAnchor="middle" className={styles.miniSub}>{ja ? 'インストーラー / ZIP' : 'Installer / ZIP'}</text>
        <rect x="182" y="18" width="112" height="72" rx="8" className={styles.miniBox} />
        <text x="238" y="48" textAnchor="middle" className={styles.miniLabel}>Linux</text>
        <text x="238" y="68" textAnchor="middle" className={styles.miniSub}>AppImage / deb / rpm</text>
        <circle cx="160" cy="54" r="12" className={styles.miniBoxFocal} />
        <path d="M160 49v9m0 0-3.5-3.5m3.5 3.5 3.5-3.5" className={styles.miniIconAccent} />
      </svg>
    )
  }
  if (step === 2) {
    return (
      <svg viewBox="0 0 320 108" className={styles.miniSvg} aria-hidden="true">
        <rect x="44" y="12" width="232" height="84" rx="8" className={styles.miniBox} />
        <text x="62" y="34" className={styles.miniLabel}>{ja ? 'モデルの取得確認' : 'Model download consent'}</text>
        <rect x="62" y="44" width="84" height="16" rx="3" className={styles.miniPillBg} />
        <text x="104" y="55" textAnchor="middle" className={styles.miniPillText}>{ja ? 'ライセンス明示' : 'License shown'}</text>
        <rect x="154" y="44" width="76" height="16" rx="3" className={styles.miniPillBg} />
        <text x="192" y="55" textAnchor="middle" className={styles.miniPillText}>{ja ? '容量・検証' : 'Size & hash'}</text>
        <rect x="62" y="68" width="122" height="20" rx="4" className={styles.miniPrimaryBtn} />
        <text x="123" y="82" textAnchor="middle" className={styles.miniPrimaryBtnText}>{ja ? '同意してダウンロード' : 'Agree and download'}</text>
      </svg>
    )
  }
  return (
    <svg viewBox="0 0 320 108" className={styles.miniSvg} aria-hidden="true">
      <rect x="20" y="20" width="168" height="68" rx="8" className={styles.miniBox} />
      <circle cx="38" cy="44" r="4.5" fill="var(--h-accent)" />
      <text x="50" y="48" className={styles.miniLabel}>{ja ? 'ワークフロー' : 'Workflow'}</text>
      <rect x="142" y="36" width="34" height="18" rx="9" className={styles.switchTrack} />
      <circle cx="153" cy="45" r="6" className={styles.switchThumb} />
      <text x="38" y="72" className={styles.miniSub}>{ja ? 'サイドバーでオンにして開始' : 'Turn on in the sidebar'}</text>
      <rect x="204" y="20" width="96" height="68" rx="8" className={styles.miniBox} />
      <path d="M252 30l-12 5v8c0 7 4.8 12 12 15 7.2-3 12-8 12-15v-8l-12-5Z" className={styles.miniIconMuted} />
      <path d="m247 44 3.5 3.5 6.5-6.5" className={styles.miniIconAccent} />
      <text x="252" y="77" textAnchor="middle" className={styles.miniSub}>{ja ? '会話文は非送信' : 'Chat stays private'}</text>
    </svg>
  )
}
