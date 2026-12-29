---
pageType: home
titleSuffix: Node-based speech, translation and plugins
releasePill: ASTAROT 0.11.0 stable · Windows / Linux
releaseNote: ASTAROT 0.11.0 is the stable release.
installLink: Installation instructions
description: How to use ASTAROT, a desktop app that connects speech recognition, translation, text to speech, voice conversion and chat reading in a node graph you can extend with plugins.
hero:
  name: ASTAROT
  headline: Connect speech recognition, translation and text to speech with nodes
  tagline: A desktop app where you build your own processing flow from audio input to captions and output. It also supports voice conversion, chat reading and plugins. Its main use today is VRChat voice chat, and it works for calls and streaming too.
  secondaryText: First setup
  secondaryLink: /en/guide/first-setup
  badges:
    - icon: local
      title: Local first
      sub: Models downloaded after consent
    - icon: vrchat
      title: Built for VRChat
      sub: Also works for calls and streams
    - icon: license
      title: MIT License
      sub: Unofficial VRCT derivative
  windowTitle: ASTAROT — Default workflow
  windowVersion: "0.11.0"
  shot:
    src: /screenshots/en/io-flow.webp
    alt: ASTAROT node graph and node inspector showing the default workflow
  legendCaption: Control how inputs reach each output by wiring cards
  legendVoice: Voice (audio)
  legendText: Text
  legendSpeech: Speech output
flow:
  kicker: Voice and text overview
  title: Follow your voice from microphone to output
  subtitle: Wire how your voice and typed text reach others, and how other players' speech and screen text become captions, in one canvas.
  linkText: How voice and text flow
  link: /en/guide/how-it-works
  diagramTitle: Default workflow overview (0.11.0)
  legendVoice: Voice (audio)
  legendText: Text
  legendSpeech: Speech audio
  legendHoverHint: Hover or focus a node to highlight its path
  points:
    - icon: merge
      title: Combine inputs into one translator
      sub: Wire your microphone and typed text into the same translation node
    - icon: toggle
      title: Switch text and speech independently
      sub: Keep your own voice while sending translated text to the chatbox
    - icon: presets
      title: Save workflows for each situation
      sub: Switch them from the sidebar or the SteamVR wrist launcher
pillars:
  kicker: Core workflows
  title: Main capabilities you can combine as needed
  subtitle: Use only the nodes your setup needs.
  linkText: Find what you want to do
  link: /en/guide/tasks
  items:
    - id: captions
      meta: ASR · Translation · OCR
      title: Turn speech and screen text into captions
      details: Transcribe your microphone and other voices with bundled speech.cpp, read chat boxes with OCR, and translate locally or through an API.
      screenshot:
        src: /screenshots/en/captions-on-screen.webp
        alt: Caption workflow nodes with a live caption overlay
      links:
        - text: Speech recognition
          link: /en/features/transcription
        - text: Translation
          link: /en/features/translation
        - text: OCR
          link: /en/features/chat-reading
    - id: voice
      meta: TTS · RVC · Virtual mic
      title: Speak text aloud and transform your voice
      details: Read chat and translations aloud with speech.cpp, in-app VOICEVOX CORE or external engines, and convert your mic voice with RVC into a virtual microphone.
      links:
        - text: Text to speech
          link: /en/features/tts
        - text: Voice changer
          link: /en/features/voice-conversion
    - id: destinations
      meta: VR · Desktop · CLI
      title: Centered on VRChat, ready for the desktop
      details: Switch workflows from the SteamVR wrist launcher, or use ASTAROT outside VRChat for voice calls, OBS captions, voice typing and CLI control.
      links:
        - text: Captions and VR
          link: /en/features/vr
        - text: OBS and WebSocket
          link: /en/features/integrations
        - text: CLI
          link: /en/features/cli
plugins:
  kicker: Plugins
  title: Plug in the processing your workflow needs
  subtitle: Insert external programs as workflow nodes across audio, text, screen regions and resident automation.
  linkText: How to use plugins
  link: /en/features/plugins
  bannerTitle: Where plugins fit in a workflow
  bannerMeta: Dashed slots accept plugin nodes (up to 4 serial stages)
  items:
    - id: tts
      tag: Audio output
      title: Read aloud with your own voice engine
      details: Connect your preferred speech synthesizer or custom TTS engine as a node to speak chat and translations in your chosen voice.
    - id: replace
      tag: Text
      title: Replace words and phrases
      details: Apply custom dictionaries, term fixes, masking or phrase expansion before or after translation.
    - id: mic-eq
      tag: Audio input
      title: Shape your microphone sound
      details: Insert noise reduction, equalization or level processing ahead of speech recognition and output.
    - id: voice-fx
      tag: Audio FX
      title: Process your voice
      details: Add pitch shifting or custom voice effects before RVC or on their own.
    - id: screen-region
      tag: Screen region
      title: Read part of a window
      details: Capture text from a chosen window region and feed it into captions, translation or speech.
    - id: custom-model
      tag: Models
      title: Drop in custom models
      details: Run speech recognition or conversion models outside the built-in catalog as external worker nodes.
    - id: resident
      tag: Resident
      title: Small resident automations
      details: Trigger notifications, log exports or routine actions from conversation events, the tray or the VR launcher.
  trustText: Plugins run with your account permissions and can access files and the network. Review permissions on registration and add only programs you trust.
  trustLinkText: Privacy and permissions
  trustLink: /en/guide/privacy
onboarding:
  kicker: Getting started and safety
  title: Three steps to start with only what you approve
  linkText: System requirements and OS support
  link: /en/guide/requirements
  steps:
    - step: 1
      label: Step 1
      title: Install for your OS
      details: Available under the MIT License for Windows (installer and ZIP) and Linux (AppImage, deb and rpm).
    - step: 2
      label: Step 2
      title: Download only approved models
      details: No AI models are bundled. Review provider, license and size before downloading.
    - step: 3
      label: Step 3
      title: Turn on a workflow and start
      details: Conversation text and audio are never sent in usage data, and external API usage stays visible in settings.
  closingTitle: Try ASTAROT 0.11.0
  closingText: Follow the English or Japanese guide from system requirements through your first workflow.
  closingSecondaryText: Find what you want to do
  closingSecondaryLink: /en/guide/tasks
---
