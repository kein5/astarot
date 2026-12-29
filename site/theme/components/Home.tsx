// The home page sections (v3 Dark Studio layout with restrained Graphite + single accent palette).
// All user-facing text lives in the frontmatter of site/en/index.md and site/ja/index.md.
import { useFrontmatter, useLang, withBase } from '@rspress/core/runtime'
import { DownloadButton } from './DownloadButton'
import {
  DestinationsHubDiagram,
  NodeFlowDiagram,
  OnboardingIllustration,
  PluginIllustration,
  PluginInsertionBanner,
  TtsRvcDiagram,
  type Lang,
  type PluginIllusId,
} from './HomeDiagrams'
import { HomeMascot } from './HomeMascot'
import styles from './Home.module.css'

interface HeroBadge {
  icon: 'local' | 'vrchat' | 'license'
  title: string
  sub: string
}

interface FlowPoint {
  icon: 'merge' | 'toggle' | 'presets'
  title: string
  sub: string
}

interface PillarLink {
  text: string
  link: string
}

interface PillarItem {
  id: 'captions' | 'voice' | 'destinations'
  meta: string
  title: string
  details: string
  screenshot?: { src: string; alt: string }
  links: PillarLink[]
}

interface PluginUseItem {
  id: PluginIllusId
  tag: string
  title: string
  details: string
}

interface OnboardingStep {
  step: 1 | 2 | 3
  label: string
  title: string
  details: string
}

interface HomeFrontmatter {
  releasePill: string
  releaseNote: string
  installLink: string
  hero: {
    name: string
    headline: string
    tagline: string
    secondaryText: string
    secondaryLink: string
    badges: HeroBadge[]
    windowTitle: string
    windowVersion: string
    shot: { src: string; alt: string }
    legendCaption: string
    legendVoice: string
    legendText: string
    legendSpeech: string
  }
  flow: {
    kicker: string
    title: string
    subtitle: string
    linkText: string
    link: string
    diagramTitle: string
    legendVoice: string
    legendText: string
    legendSpeech: string
    legendHoverHint: string
    points: FlowPoint[]
  }
  pillars: {
    kicker: string
    title: string
    subtitle: string
    linkText: string
    link: string
    items: PillarItem[]
  }
  plugins: {
    kicker: string
    title: string
    subtitle: string
    linkText: string
    link: string
    bannerTitle: string
    bannerMeta: string
    items: PluginUseItem[]
    trustText: string
    trustLinkText: string
    trustLink: string
  }
  onboarding: {
    kicker: string
    title: string
    linkText: string
    link: string
    steps: OnboardingStep[]
    closingTitle: string
    closingText: string
    closingSecondaryText: string
    closingSecondaryLink: string
  }
}

function BadgeIcon({ icon }: { icon: HeroBadge['icon'] }) {
  switch (icon) {
    case 'local':
      return (
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
          <rect x="3" y="4" width="18" height="12" rx="2" />
          <path d="M8 20h8m-4-4v4" />
        </svg>
      )
    case 'vrchat':
      return (
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
          <path d="M4 11a8 8 0 0 1 16 0v4a2 2 0 0 1-2 2h-2v-6h4M4 11v4a2 2 0 0 0 2 2h2v-6H4" />
        </svg>
      )
    case 'license':
      return (
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
          <path d="M12 3 4 7v5c0 5 3.4 8.6 8 10 4.6-1.4 8-5 8-10V7l-8-4Z" />
          <path d="m9 12 2 2 4-4" />
        </svg>
      )
  }
}

function FlowPointIcon({ icon }: { icon: FlowPoint['icon'] }) {
  switch (icon) {
    case 'merge':
      return (
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true">
          <circle cx="6" cy="6" r="3" />
          <circle cx="18" cy="18" r="3" />
          <path d="M9 6h4a4 4 0 0 1 4 4v5" />
        </svg>
      )
    case 'toggle':
      return (
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true">
          <rect x="2" y="7" width="20" height="10" rx="5" />
          <circle cx="16" cy="12" r="3" fill="currentColor" />
        </svg>
      )
    case 'presets':
      return (
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true">
          <rect x="3" y="4" width="7" height="7" rx="1.5" />
          <rect x="14" y="4" width="7" height="7" rx="1.5" />
          <rect x="3" y="13" width="18" height="7" rx="1.5" />
        </svg>
      )
  }
}

export function HomeHero() {
  const { frontmatter } = useFrontmatter()
  const fm = frontmatter as unknown as HomeFrontmatter
  const lang: Lang = useLang() === 'ja' ? 'ja' : 'en'
  const { hero, releasePill, releaseNote, installLink } = fm

  return (
    <section className={styles.heroBand}>
      <div className={styles.container}>
        <div className={styles.heroSplit}>
          <div className={styles.heroCopy}>
            <div className={styles.releasePill}>
              <span className={styles.releaseDot} aria-hidden="true" />
              <span>{releasePill}</span>
            </div>
            <h1 className={styles.heroTitle}>
              <span className={styles.srOnly}>{hero.name}: </span>
              {hero.headline}
            </h1>
            <p className={styles.heroLead}>{hero.tagline}</p>

            <div className={styles.actions}>
              <DownloadButton install={`/${lang}/guide/install`} />
              <div className={styles.action}>
                <a className={styles.ghostButton} href={withBase(hero.secondaryLink)}>
                  <span>{hero.secondaryText}</span>
                  <span className={styles.arrow} aria-hidden="true">→</span>
                </a>
              </div>
            </div>

            <p className={styles.release}>
              {releaseNote} <a href={withBase(`/${lang}/guide/install`)}>{installLink}</a>
            </p>

            <div className={styles.heroBadges}>
              {hero.badges.map((badge) => (
                <div key={badge.title} className={styles.heroBadge}>
                  <div className={styles.heroBadgeHead}>
                    <BadgeIcon icon={badge.icon} />
                    <span className={styles.heroBadgeTitle}>{badge.title}</span>
                  </div>
                  <span className={styles.heroBadgeSub}>{badge.sub}</span>
                </div>
              ))}
            </div>
          </div>

          <div className={styles.heroStage}>
            <div className={styles.appWindow}>
              <div className={styles.appBar} aria-hidden="true">
                <div className={styles.appDots}>
                  <span />
                  <span />
                  <span />
                </div>
                <span>{hero.windowTitle}</span>
                <span>{hero.windowVersion}</span>
              </div>
              <img
                src={withBase(hero.shot.src)}
                alt={hero.shot.alt}
                width={2480}
                height={1120}
              />
            </div>
            <div className={styles.portLegend}>
              <span>{hero.legendCaption}</span>
              <div className={styles.portPills}>
                <span>
                  <i className={`${styles.portDot} ${styles.portVoice}`} aria-hidden="true" />
                  {hero.legendVoice}
                </span>
                <span>
                  <i className={`${styles.portDot} ${styles.portText}`} aria-hidden="true" />
                  {hero.legendText}
                </span>
                <span>
                  <i className={`${styles.portDot} ${styles.portSpeech}`} aria-hidden="true" />
                  {hero.legendSpeech}
                </span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  )
}

export function HomeSections() {
  const { frontmatter } = useFrontmatter()
  const fm = frontmatter as unknown as HomeFrontmatter
  const lang: Lang = useLang() === 'ja' ? 'ja' : 'en'
  const { flow, pillars, plugins, onboarding } = fm

  const topPlugins = plugins.items.slice(0, 4)
  const bottomPlugins = plugins.items.slice(4)

  return (
    <div className={styles.homeRoot}>
      {/* Section 2: End-to-End Node Flow Diagram */}
      <section className={`${styles.band} ${styles.bandCanvas}`}>
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <p className={styles.kicker}>{flow.kicker}</p>
              <h2>{flow.title}</h2>
              <p className={styles.sectionLead}>{flow.subtitle}</p>
            </div>
            <a className={styles.sectionLink} href={withBase(flow.link)}>
              {flow.linkText} <span className={styles.arrow} aria-hidden="true">→</span>
            </a>
          </div>

          <div className={styles.flowFrame}>
            <div className={styles.flowTop}>
              <strong>{flow.diagramTitle}</strong>
              <div className={styles.flowLegend}>
                <span>
                  <i className={`${styles.legendLine} ${styles.legendVoice}`} aria-hidden="true" />
                  {flow.legendVoice}
                </span>
                <span>
                  <i className={`${styles.legendLine} ${styles.legendText}`} aria-hidden="true" />
                  {flow.legendText}
                </span>
                <span>
                  <i className={styles.legendLineDashed} aria-hidden="true" />
                  {flow.legendSpeech}
                </span>
                <span className={styles.legendHint}>{flow.legendHoverHint}</span>
              </div>
            </div>

            <div className={styles.flowScroll}>
              <NodeFlowDiagram lang={lang} />
            </div>

            <div className={styles.flowStrip}>
              {flow.points.map((point) => (
                <div key={point.title} className={styles.flowNote}>
                  <FlowPointIcon icon={point.icon} />
                  <div>
                    <strong>{point.title}</strong>
                    <span>{point.sub}</span>
                  </div>
                </div>
              ))}
            </div>
          </div>
        </div>
      </section>

      {/* Section 3: Three Visual Pillars */}
      <section className={`${styles.band} ${styles.bandGround}`}>
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <p className={styles.kicker}>{pillars.kicker}</p>
              <h2>{pillars.title}</h2>
              <p className={styles.sectionLead}>{pillars.subtitle}</p>
            </div>
            <a className={styles.sectionLink} href={withBase(pillars.link)}>
              {pillars.linkText} <span className={styles.arrow} aria-hidden="true">→</span>
            </a>
          </div>

          <div className={styles.pillarsGrid}>
            {pillars.items.map((item) => (
              <article key={item.id} className={styles.pillar}>
                <div className={styles.pillarVisual}>
                  {item.id === 'captions' && item.screenshot ? (
                    <img
                      src={withBase(item.screenshot.src)}
                      alt={item.screenshot.alt}
                      width={1280}
                      height={840}
                    />
                  ) : item.id === 'voice' ? (
                    <TtsRvcDiagram lang={lang} />
                  ) : (
                    <DestinationsHubDiagram lang={lang} />
                  )}
                </div>
                <div className={styles.pillarBody}>
                  <div className={styles.pillarMeta}>{item.meta}</div>
                  <h3>{item.title}</h3>
                  <p>{item.details}</p>
                  <div className={styles.pillarLinks}>
                    {item.links.map((entry) => (
                      <a key={entry.link} href={withBase(entry.link)}>
                        <span>{entry.text}</span>
                        <span className={styles.arrow} aria-hidden="true">→</span>
                      </a>
                    ))}
                  </div>
                </div>
              </article>
            ))}
          </div>
        </div>
      </section>

      {/* Section 4: Plugins (7 Concrete Use Cases) */}
      <section className={`${styles.band} ${styles.bandCanvas}`}>
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <p className={styles.kicker}>{plugins.kicker}</p>
              <h2>{plugins.title}</h2>
              <p className={styles.sectionLead}>{plugins.subtitle}</p>
            </div>
            <a className={styles.sectionLink} href={withBase(plugins.link)}>
              {plugins.linkText} <span className={styles.arrow} aria-hidden="true">→</span>
            </a>
          </div>

          <div className={styles.pluginBanner}>
            <div className={styles.pluginBannerTop}>
              <strong>{plugins.bannerTitle}</strong>
              <span>{plugins.bannerMeta}</span>
            </div>
            <div className={styles.flowScroll}>
              <PluginInsertionBanner lang={lang} />
            </div>
          </div>

          <div className={styles.pluginGrid4}>
            {topPlugins.map((item) => (
              <article key={item.id} className={styles.pluginCard}>
                <div className={styles.pluginIllus}>
                  <PluginIllustration id={item.id} lang={lang} />
                </div>
                <div className={styles.pluginBody}>
                  <span className={styles.pluginTag}>{item.tag}</span>
                  <h3>{item.title}</h3>
                  <p>{item.details}</p>
                </div>
              </article>
            ))}
          </div>

          <div className={styles.pluginGrid3}>
            {bottomPlugins.map((item) => (
              <article key={item.id} className={styles.pluginCard}>
                <div className={styles.pluginIllus}>
                  <PluginIllustration id={item.id} lang={lang} />
                </div>
                <div className={styles.pluginBody}>
                  <span className={styles.pluginTag}>{item.tag}</span>
                  <h3>{item.title}</h3>
                  <p>{item.details}</p>
                </div>
              </article>
            ))}
          </div>

          <div className={styles.pluginTrust}>
            <span>{plugins.trustText}</span>
            <a className={styles.sectionLink} href={withBase(plugins.trustLink)}>
              {plugins.trustLinkText} <span className={styles.arrow} aria-hidden="true">→</span>
            </a>
          </div>
        </div>
      </section>

      {/* Section 5: 3-Step Onboarding & Safety + Mascot Closing Band */}
      <section className={`${styles.band} ${styles.bandGround}`}>
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <p className={styles.kicker}>{onboarding.kicker}</p>
              <h2>{onboarding.title}</h2>
            </div>
            <a className={styles.sectionLink} href={withBase(onboarding.link)}>
              {onboarding.linkText} <span className={styles.arrow} aria-hidden="true">→</span>
            </a>
          </div>

          <div className={styles.stepsGrid}>
            {onboarding.steps.map((step) => (
              <article key={step.step} className={styles.stepCard}>
                <div className={styles.stepIllus}>
                  <OnboardingIllustration step={step.step} lang={lang} />
                </div>
                <div className={styles.stepBody}>
                  <div className={styles.stepNum}>{step.label}</div>
                  <h3>{step.title}</h3>
                  <p>{step.details}</p>
                </div>
              </article>
            ))}
          </div>

          <div className={styles.closingBand}>
            <div className={styles.closingMain}>
              <div className={styles.closingCopy}>
                <h2>{onboarding.closingTitle}</h2>
                <p>{onboarding.closingText}</p>
              </div>
              <div className={styles.closingActions}>
                <DownloadButton install={`/${lang}/guide/install`} />
                <div className={styles.action}>
                  <a className={styles.ghostButton} href={withBase(onboarding.closingSecondaryLink)}>
                    <span>{onboarding.closingSecondaryText}</span>
                    <span className={styles.arrow} aria-hidden="true">→</span>
                  </a>
                </div>
              </div>
            </div>
            <div className={styles.closingMascot}>
              <HomeMascot />
            </div>
          </div>
        </div>
      </section>
    </div>
  )
}
