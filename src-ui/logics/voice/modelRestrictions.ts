// What a user acknowledges one by one, apart from the general consent, before a catalog model
// downloads (#411). The catalog row's `restrictions` comes from the model's license
// (native/ops/src/downloads/catalog.rs `license_restrictions`): `non_commercial` for a Creative
// Commons NonCommercial license such as NLLB-200's CC-BY-NC-4.0, `gemma_terms` for the Gemma
// Terms of Use, whose Prohibited Use Policy binds the user too (ADR-015), `no_voice_conversion` for
// a VOICEVOX voice model with a character whose terms forbid voice conversion (ADR-019): its
// speech does not go through the voice changer. The other kinds of a VOICEVOX voice model are the
// uses its characters' terms restrict (TERMS.txt of the release, Issue #1747): non-commercial use
// by individuals only (`personal_non_commercial`), use with a company only after asking
// (`company_use_needs_permission`), commercial use only after asking
// (`commercial_use_needs_permission`), and no audio works, voice material or games
// (`no_audio_works`). The start request names every one in `acknowledged`; the backend refuses
// the download without them (`model_download_restriction_unacknowledged`). A model without
// restrictions sends the same request as before.
export type Restriction = "non_commercial" | "gemma_terms" | "no_voice_conversion" | "personal_non_commercial" | "company_use_needs_permission"
    | "commercial_use_needs_permission" | "no_audio_works";

// The kinds a VOICEVOX character's terms give (native/model-catalog/src/voicevox.rs, RESTRICTIONS).
// Their words name the characters (`names`) rather than the license.
export const CHARACTER_RESTRICTIONS: readonly Restriction[] = ["no_voice_conversion", "personal_non_commercial", "company_use_needs_permission",
    "commercial_use_needs_permission", "no_audio_works"];

// The kinds the dialog has words for (model_downloads.restriction.<kind> in locales/).
export const RESTRICTIONS: readonly Restriction[] = ["non_commercial", "gemma_terms", ...CHARACTER_RESTRICTIONS];

// The kinds of a VOICEVOX character's terms that limit how the voice may be used, as opposed to
// what the app does with it (`no_voice_conversion`).
export const USE_RESTRICTIONS: readonly Restriction[] = CHARACTER_RESTRICTIONS.filter(kind => kind !== "no_voice_conversion");

// Names joined the way the UI language lists things in a sentence ("A and B", "A、B").
export function nameList(names: readonly string[], language: string | null | undefined): string {
    try { return new Intl.ListFormat(language || "en", { type: "conjunction" }).format(names); }
    catch { return names.join(", "); }
}

// The words of a restriction: the license, and for a kind of a character's terms the characters
// of the row that carry it, listed in `language`.
export function restrictionValues(model: { license?: unknown; voices?: unknown }, kind: string, language: string | null | undefined): Record<string, string> {
    const license = typeof model.license === "string" ? model.license : "";
    if (!(CHARACTER_RESTRICTIONS as readonly string[]).includes(kind)) return { license };
    return { license, names: nameList(charactersWith(model, kind), language) };
}

// The characters of a VOICEVOX voice pack's row (`voices`) whose terms carry `kind`, by name, in
// the pack's order. A row without voices has none.
export function charactersWith(model: { voices?: unknown } | null | undefined, kind: string): string[] {
    const voices: unknown[] = Array.isArray(model?.voices) ? model.voices : [];
    return voices.flatMap(voice => {
        if (typeof voice !== "object" || voice === null) return [];
        const { name, restrictions } = voice as { name?: unknown; restrictions?: unknown };
        return typeof name === "string" && Array.isArray(restrictions) && restrictions.includes(kind) ? [name] : [];
    });
}

export type RestrictedModel = { id: string; catalog_version: string; restrictions?: unknown };

export type StartRequest = { id: string; consent: true; catalog_version: string; acknowledged?: Restriction[] };

// The row's restrictions the dialog can show. An unknown kind is kept, so that it is listed and
// keeps the download from starting rather than being dropped unseen.
export function restrictionsOf(model: { restrictions?: unknown } | null | undefined): string[] {
    const listed: unknown = model?.restrictions;
    const kinds: unknown[] = Array.isArray(listed) ? listed : [];
    return [...new Set(kinds.filter((kind): kind is string => typeof kind === "string"))];
}

// Whether the review may start: the consent, and each restriction ticked. A kind the UI has no
// words for cannot be acknowledged.
export function canStart(model: { restrictions?: unknown }, consent: boolean, acknowledged: readonly string[]): boolean {
    return consent && restrictionsOf(model).every(kind => (RESTRICTIONS as readonly string[]).includes(kind) && acknowledged.includes(kind));
}

// The body of /run/start_model_download for the model shown in the review, with the catalog
// version the user saw and the restrictions the user ticked. A model without restrictions
// sends no `acknowledged`.
export function startRequest(model: RestrictedModel, acknowledged: readonly string[] = []): StartRequest {
    const restrictions = restrictionsOf(model);
    const request: StartRequest = { id: model.id, consent: true, catalog_version: model.catalog_version };
    if (!restrictions.length) return request;
    return { ...request, acknowledged: restrictions.filter(kind => acknowledged.includes(kind)) as Restriction[] };
}

// The date of a link to a copy on the Internet Archive (web.archive.org, `/web/<YYYYMMDDhhmmss>/…`),
// as YYYY-MM-DD; null for any other link. A terms page its site no longer serves is linked that way,
// and the UI says it is a copy of that date.
export function archivedOn(url: string | null | undefined): string | null {
    const match = /^https:\/\/web\.archive\.org\/web\/(\d{4})(\d{2})(\d{2})\d{6}\//.exec(url ?? "");
    return match ? `${match[1]}-${match[2]}-${match[3]}` : null;
}

// The characters of a VOICEVOX voice pack's row whose terms limit how the voice may be used
// (USE_RESTRICTIONS), in the pack's order: its card names them.
export function limitedCharacters(model: { voices?: unknown } | null | undefined): string[] {
    const limited = new Set(USE_RESTRICTIONS.flatMap(kind => charactersWith(model, kind)));
    return charactersOf(model).filter(name => limited.has(name));
}

// The names of a VOICEVOX voice pack's characters, in the pack's order.
function charactersOf(model: { voices?: unknown } | null | undefined): string[] {
    const voices: unknown[] = Array.isArray(model?.voices) ? model.voices : [];
    return voices.flatMap(voice => {
        const name = typeof voice === "object" && voice !== null ? (voice as { name?: unknown }).name : undefined;
        return typeof name === "string" ? [name] : [];
    });
}
