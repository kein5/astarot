# Segal

[日本語版](#segal日本語版)

Segal is the UI design system of ASTAROT: the shared React components its screens are built from, such as `Button`, `Select`, `Dialog` and `Item`. It began as the settings kit of #452. From 2026-11-29 it is a package of its own inside this repository, `astarot-segal` ([#689](https://github.com/kein5/astarot/issues/689)). ASTAROT is its only user for now. It moves to its own repository, [kein5/segal](https://github.com/kein5/segal), when a second project uses it.

The components, their looks and where their behavior comes from are listed in the [settings screen component experiment](../../docs/design/components/README.md). The rules for components are in [`DESIGN.md`](../../DESIGN.md), "Components".

## What a page needs to use Segal

- React 19 and React DOM, through which the tooltip draws its bubble at the end of the page.
- A Vite build with vanilla-extract's plugin (`@vanilla-extract/vite-plugin`) and `vite-plugin-svgr`. Segal is published as its TypeScript sources, so the page's build compiles them: the `.css.ts` styles become CSS, and an icon is imported as `./assets/<name>.svg?react`.
- The design tokens, as CSS custom properties on the page. The components take every color, corner radius and motion value from them. `src/theme.css.ts` lists their names. ASTAROT defines their values in `src-ui/views/app/_index_css/variables.css`.

## What the package exports

| Import | What it gives |
|---|---|
| `astarot-segal` | The components and the types of their props, and `useAppear`, the entrance of a surface that a screen shows itself |
| `astarot-segal/theme` | `vars`, the typed names of the tokens Segal uses (`vars.dark_850_color` is `var(--dark_850_color)`), and their type `TokenName` |
| `astarot-segal/styles` | The style values the components share: `focusRing`, `colourTransition`, `disabledLook` and `tooltipContent` (the tooltip's bubble), for a page's own controls that have to look like the components |

The sources import only their own files and the packages that `package.json` names. `src/kit.test.ts` checks this, and checks that `src/theme.css.ts` lists exactly the tokens the sources use.

## Tests and the type check

The tests are beside the sources (`src/*.test.ts`). They run with the UI's tests in `python tools/dev.py check --scope ui`. To run only Segal's:

```sh
npm test -w astarot-segal
npm run typecheck -w astarot-segal
```

The tests draw the components with the UI's test harness (`src-ui/logics/test/hookHarness.ts`) and run on the repository's Vitest configuration. The type check reads the sources with Segal's own `tsconfig.json`, which has none of the app's path aliases, so a source that reaches into the app fails it.

## Version

The package has a version of its own, separate from the app's. It starts at 0.1.0.

## License

MIT, as the rest of ASTAROT ([`LICENSE`](../../LICENSE)). The components follow the designs of shadcn/ui's components; [`NOTICE.md`](../../NOTICE.md) has its license.

---

# Segal（日本語版）

SegalはASTAROTのUIのデザインシステムです。画面を組み立てる共通のReactの部品（`Button`、`Select`、`Dialog`、`Item`など）を持ちます。#452の設定画面の部品から始まり、2026-11-29からこのリポジトリの中の独立したパッケージ`astarot-segal`になりました（[#689](https://github.com/kein5/astarot/issues/689)）。いまの利用者はASTAROTだけです。2つ目のプロジェクトが使うようになったら、専用のリポジトリ[kein5/segal](https://github.com/kein5/segal)へ移します。

部品の一覧、見た目、振る舞いの元は[設定画面の部品の実験](../../docs/design/components/README.md#設定画面の部品の実験452日本語版)にあります。部品の決まりは[`DESIGN.md`](../../DESIGN.md)の「Components」にあります。

## Segalを使うページに要るもの

- React 19とReact DOM。吹き出しはReact DOMでページの末尾に描きます。
- vanilla-extractのプラグイン（`@vanilla-extract/vite-plugin`）と`vite-plugin-svgr`を入れたViteのビルド。SegalはTypeScriptのソースのまま渡すので、ページのビルドがコンパイルします。`.css.ts`のスタイルはCSSになり、アイコンは`./assets/<名前>.svg?react`としてimportします。
- ページのCSSのカスタムプロパティとして定義したデザイントークン。部品は色、角丸、動きの値をすべてトークンから取ります。名前の一覧は`src/theme.css.ts`にあります。ASTAROTは値を`src-ui/views/app/_index_css/variables.css`で定義しています。

## パッケージが出すもの

| import | 得られるもの |
|---|---|
| `astarot-segal` | 部品とそのpropsの型。画面が自分で出す面の現れ方の`useAppear` |
| `astarot-segal/theme` | Segalが使うトークンの型付きの名前`vars`（`vars.dark_850_color`は`var(--dark_850_color)`）と、その型`TokenName` |
| `astarot-segal/styles` | 部品が共有するスタイルの値`focusRing`、`colourTransition`、`disabledLook`、`tooltipContent`（吹き出しの見た目）。部品と同じ見た目にするページ側の部品のため |

ソースがimportするのは、自分のファイルと、`package.json`に書いたパッケージだけです。`src/kit.test.ts`がこれを確かめ、`src/theme.css.ts`の名前がソースの使うトークンとちょうど同じであることも確かめます。

## 試験と型の検査

試験はソースの隣にあります（`src/*.test.ts`）。`python tools/dev.py check --scope ui`でUIの試験と一緒に動きます。Segalの分だけを動かすときは次のとおりです。

```sh
npm test -w astarot-segal
npm run typecheck -w astarot-segal
```

試験はUIの試験の道具（`src-ui/logics/test/hookHarness.ts`）で部品を描き、リポジトリのVitestの設定で動きます。型の検査はSegal専用の`tsconfig.json`でソースを読みます。アプリのパスの別名を持たないので、アプリの中を参照するソースはここで失敗します。

## 版

パッケージはアプリとは別の、自分の版を持ちます。最初の版は0.1.0です。

## ライセンス

ASTAROTのほかの部分と同じMITです（[`LICENSE`](../../LICENSE)）。部品はshadcn/uiの部品の設計に寄せています。そのライセンスは[`NOTICE.md`](../../NOTICE.md)にあります。
