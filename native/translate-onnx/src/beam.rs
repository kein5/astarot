//! Beam search with the decoding the app has had from CTranslate2 4.8.4.
//!
//! The rules, for a beam of size B and a target prefix of P tokens. This describes the
//! behaviour; it is not a port of that code.
//!
//! - The decoder starts from the start token. The prefix (the target language) is forced:
//!   the first beam takes it at no cost and the other beams never win.
//! - Each step takes the 2·B best continuations over all beams, by total log-probability.
//! - On the first free step, an end token among the continuations other than the best one
//!   is replaced by a continuation that can never win. The best one may end the sentence.
//! - Of the first B continuations, one that ends the sentence is recorded as a hypothesis,
//!   and its place goes to the next of the remaining B that does not end it.
//! - The search ends once B hypotheses are recorded, or after `max_length` tokens, where the
//!   B continuations of that step are recorded as they are.
//! - A hypothesis holds the prefix, the text and its end token. Its score is its total
//!   log-probability divided by its number of tokens. The best score wins.

/// What the search asks of a model: the scores of every next token for each beam.
pub trait Scorer {
    type Error;

    /// The number of token ids.
    fn vocabulary(&self) -> usize;

    /// The unnormalized scores (logits) of the next token, `tokens.len() × vocabulary` row
    /// by row. Beam `i` continues the earlier beam `origins[i]` with `tokens[i]`. The first
    /// call has a single beam: the start token, with origin 0.
    fn step(&mut self, tokens: &[u32], origins: &[usize]) -> Result<Vec<f32>, Self::Error>;
}

#[derive(Clone, Debug)]
pub struct Search {
    pub beam_size: usize,
    /// The most tokens a hypothesis has, prefix and end token included.
    pub max_length: usize,
    pub start: u32,
    pub end: u32,
    /// Forced first tokens: the target language.
    pub prefix: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hypothesis {
    /// The prefix, the text and, when the sentence ended, the end token.
    pub tokens: Vec<u32>,
    /// Total log-probability divided by the number of tokens.
    pub score: f32,
}

/// The score of a continuation that can never win.
const NEVER: f32 = -1e10;

/// Keep the first occurrence of equal scores, including ties across beams.
fn insert(best: &mut Vec<(f32, usize)>, count: usize, score: f32, index: usize) {
    if best.len() == count && score <= best[count - 1].0 {
        return;
    }
    let at = best.partition_point(|held| held.0 >= score);
    best.insert(at, (score, index));
    best.truncate(count);
}

fn rank(rows: &[f32], vocabulary: usize, totals: &[f32], count: usize, start: usize) -> Vec<(f32, usize)> {
    let mut best = Vec::with_capacity(count + 1);
    for (beam, (row, total)) in rows.chunks(vocabulary).zip(totals).enumerate() {
        let highest = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let sum: f32 = row.iter().map(|value| (value - highest).exp()).sum();
        let offset = highest + sum.ln();
        for (token, value) in row.iter().enumerate() {
            insert(&mut best, count, (value - offset) + total, start + beam * vocabulary + token);
        }
    }
    best
}

/// Each shard can contribute at most `count` winners. Merge in beam order
/// so ties have the same outcome regardless of when the workers finish.
fn continuations(logits: &[f32], vocabulary: usize, totals: &[f32], count: usize) -> Vec<(f32, usize)> {
    if logits.len() < 256 * 1024 || totals.len() < 2 {
        return rank(logits, vocabulary, totals, count, 0);
    }
    let rows = totals.len().div_ceil(4);
    std::thread::scope(|scope| {
        let mut parts = logits.chunks(rows * vocabulary).zip(totals.chunks(rows)).enumerate();
        let (_, (first, scores)) = parts.next().unwrap();
        let jobs: Vec<_> = parts.map(|(i, (chunk, scores))| {
            let work = move || rank(chunk, vocabulary, scores, count, i * rows * vocabulary);
            (std::thread::Builder::new().spawn_scoped(scope, work), work)
        }).collect();
        let mut best = rank(first, vocabulary, scores, count, 0);
        for (job, work) in jobs {
            let winners = match job {
                Ok(handle) => handle.join().unwrap(),
                Err(_) => work(),
            };
            for (score, index) in winners {
                insert(&mut best, count, score, index);
            }
        }
        best
    })
}

/// One continuation: its total log-probability, the beam it continues, its token.
#[derive(Clone, Copy)]
struct Candidate {
    total: f32,
    beam: usize,
    token: u32,
}

/// The best hypothesis. It ends with `settings.end` unless the length limit cut it.
pub fn search<S: Scorer>(scorer: &mut S, settings: &Search) -> Result<Hypothesis, S::Error> {
    let beam_size = settings.beam_size.max(1);
    let max_length = settings.max_length.max(1);
    let candidates = beam_size * 2;
    let vocabulary = scorer.vocabulary();
    let prefix = &settings.prefix;

    // The beams that go on: their tokens so far and their total log-probability.
    let mut sequences: Vec<Vec<u32>> = vec![Vec::new()];
    let mut totals: Vec<f32> = vec![0.0];
    let mut last: Vec<u32> = vec![settings.start];
    let mut origins: Vec<usize> = vec![0];
    let mut finished: Vec<Hypothesis> = Vec::new();

    for step in 0..max_length {
        let logits = scorer.step(&last, &origins)?;
        let chosen: Vec<Candidate> = if step < prefix.len() {
            (0..candidates)
                .map(|k| Candidate { total: if k == 0 { 0.0 } else { NEVER }, beam: 0, token: prefix[step] })
                .collect()
        } else {
            let mut chosen: Vec<Candidate> = continuations(&logits, vocabulary, &totals, candidates)
                .into_iter()
                .map(|(total, index)| Candidate { total, beam: index / vocabulary, token: (index % vocabulary) as u32 })
                .collect();
            if step == prefix.len() {
                for candidate in chosen.iter_mut().skip(1) {
                    if candidate.token == settings.end {
                        *candidate = Candidate { total: NEVER, beam: 0, token: 0 };
                    }
                }
            }
            chosen
        };
        let extended = |candidate: &Candidate| {
            let mut tokens = sequences[candidate.beam].clone();
            tokens.push(candidate.token);
            tokens
        };

        let last_step = step + 1 == max_length;
        let mut spare = beam_size;
        let mut kept: Vec<usize> = Vec::with_capacity(beam_size);
        for k in 0..beam_size.min(chosen.len()) {
            let mut continues = k;
            if (chosen[k].token == settings.end && step >= prefix.len()) || last_step {
                finished.push(Hypothesis { tokens: extended(&chosen[k]), score: chosen[k].total });
                // Another continuation, one that does not end the sentence, takes this place.
                if let Some(other) = (spare..chosen.len()).find(|other| chosen[*other].token != settings.end) {
                    continues = other;
                    spare = other + 1;
                }
            }
            kept.push(continues);
        }
        if last_step || finished.len() >= beam_size {
            break;
        }
        let next: Vec<Candidate> = kept.iter().map(|index| chosen[*index]).collect();
        sequences = next.iter().map(extended).collect();
        totals = next.iter().map(|candidate| candidate.total).collect();
        last = next.iter().map(|candidate| candidate.token).collect();
        origins = next.iter().map(|candidate| candidate.beam).collect();
    }

    for hypothesis in &mut finished {
        hypothesis.score /= hypothesis.tokens.len() as f32;
    }
    // Of equal scores, the one recorded first.
    let mut best = 0;
    for (index, hypothesis) in finished.iter().enumerate() {
        if hypothesis.score > finished[best].score {
            best = index;
        }
    }
    Ok(finished.swap_remove(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_ranking_matches_a_serial_scan_including_cross_beam_ties() {
        let vocabulary = 65537;
        let totals = [0., -2., 0., -1., 0.];
        let mut row: Vec<_> = (0..vocabulary).map(|i| -((i % 1000) as f32)).collect();
        row[vocabulary - 1] = 1.;
        let logits = row.repeat(totals.len());
        let best = continuations(&logits, vocabulary, &totals, 10);
        assert_eq!(best, rank(&logits, vocabulary, &totals, 10, 0));
        assert_eq!(best[..3].iter().map(|pair| pair.1).collect::<Vec<_>>(), [vocabulary - 1, 3 * vocabulary - 1, 5 * vocabulary - 1]);
        assert_eq!(best[3].1, 0);
    }

    /// A model over a tiny vocabulary whose next-token probabilities depend on the tokens so far.
    struct Table<F: Fn(&[u32]) -> Vec<f32>> {
        vocabulary: usize,
        beams: Vec<Vec<u32>>,
        calls: Vec<(Vec<u32>, Vec<usize>)>,
        probabilities: F,
    }

    impl<F: Fn(&[u32]) -> Vec<f32>> Table<F> {
        fn new(vocabulary: usize, probabilities: F) -> Self {
            Table { vocabulary, beams: Vec::new(), calls: Vec::new(), probabilities }
        }
    }

    impl<F: Fn(&[u32]) -> Vec<f32>> Scorer for Table<F> {
        type Error = ();

        fn vocabulary(&self) -> usize {
            self.vocabulary
        }

        fn step(&mut self, tokens: &[u32], origins: &[usize]) -> Result<Vec<f32>, ()> {
            self.calls.push((tokens.to_vec(), origins.to_vec()));
            // The cache a real decoder keeps: each beam's tokens, reordered by its origin.
            self.beams = tokens
                .iter()
                .zip(origins)
                .map(|(token, origin)| {
                    let mut beam = self.beams.get(*origin).cloned().unwrap_or_default();
                    beam.push(*token);
                    beam
                })
                .collect();
            Ok(self.beams.iter().flat_map(|beam| (self.probabilities)(beam)).map(|p: f32| p.max(1e-30).ln()).collect())
        }
    }

    const START: u32 = 2;
    const END: u32 = 1;
    const LANG: u32 = 4;

    fn settings(beam_size: usize, max_length: usize) -> Search {
        Search { beam_size, max_length, start: START, end: END, prefix: vec![LANG] }
    }

    fn one_hot(size: usize, token: usize) -> Vec<f32> {
        let mut row = vec![0.0; size];
        row[token] = 1.0;
        row
    }

    #[test]
    fn the_prefix_is_forced_and_free_and_the_score_counts_every_token() {
        let mut model = Table::new(6, |beam| match beam.len() {
            1 => vec![1.0; 6], // the start token's row: overridden by the prefix
            2 => one_hot(6, 3),
            _ => one_hot(6, END as usize),
        });
        let best = search(&mut model, &settings(2, 16)).unwrap();
        assert_eq!(best.tokens, [LANG, 3, END]);
        assert!(best.score.abs() < 1e-4, "{}", best.score);
        // The first call has the start token alone; the next has the forced token on every beam.
        assert_eq!(model.calls[0], (vec![START], vec![0]));
        assert_eq!(model.calls[1], (vec![LANG, LANG], vec![0, 0]));
    }

    #[test]
    fn a_likelier_whole_sentence_beats_the_greedy_first_token() {
        let probabilities = |beam: &[u32]| match beam {
            [START] => vec![1.0; 7],
            [START, LANG] => vec![0.0, 0.0, 0.0, 0.55, 0.0, 0.45, 0.0],
            [START, LANG, 3] => vec![0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5],
            [START, LANG, 5] => one_hot(7, 6),
            _ => one_hot(7, END as usize),
        };
        let best = search(&mut Table::new(7, probabilities), &settings(2, 16)).unwrap();
        assert_eq!(best.tokens, [LANG, 5, 6, END]);
        let greedy = search(&mut Table::new(7, probabilities), &settings(1, 16)).unwrap();
        assert_eq!(greedy.tokens[..2], [LANG, 3]);
    }

    #[test]
    fn on_the_first_free_step_only_the_best_continuation_may_end() {
        // The end is the likeliest first token: the empty sentence is a hypothesis.
        let mut model = Table::new(5, |beam| match beam.len() {
            2 => vec![0.0, 0.9, 0.0, 0.1, 0.0],
            _ => one_hot(5, END as usize),
        });
        let best = search(&mut model, &settings(2, 16)).unwrap();
        assert_eq!(best.tokens, [LANG, END]);
        // The end in second place is not: [LANG, 3, END] is found instead of [LANG, END].
        let mut model = Table::new(5, |beam| match beam.len() {
            2 => vec![0.0, 0.3, 0.0, 0.7, 0.0],
            _ => one_hot(5, END as usize),
        });
        assert_eq!(search(&mut model, &settings(2, 16)).unwrap().tokens, [LANG, 3, END]);
        // Not even when it would win: ln(0.45)/2 = -0.399 would beat every sentence after 3, at
        // ln(0.55 × 0.25)/4 = -0.496.
        let mut model = Table::new(9, |beam| match beam {
            [START] => vec![1.0; 9],
            [START, LANG] => vec![0.0, 0.45, 0.0, 0.55, 0.0, 0.0, 0.0, 0.0, 0.0],
            [START, LANG, 3] => vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.25, 0.25],
            _ => one_hot(9, END as usize),
        });
        assert_eq!(search(&mut model, &settings(2, 16)).unwrap().tokens, [LANG, 3, 5, END]);
    }

    #[test]
    fn each_step_takes_twice_the_beam_size_of_continuations() {
        // Three beams after the first free step: [LANG, 3], [LANG, 5] and [LANG, 6]. On the next
        // step the six best continuations are [LANG, 3, END], [LANG, 3, 6], [LANG, 3, 7],
        // [LANG, 5, END], [LANG, 6, END] and [LANG, 3, 8]: the first ends, and its place goes to
        // the sixth, the first of the spare three that does not end.
        let mut model = Table::new(9, |beam| match beam {
            [START] => vec![1.0; 9],
            [START, LANG] => vec![0.0, 0.0, 0.0, 0.6, 0.0, 0.25, 0.15, 0.0, 0.0],
            [START, LANG, 3] => vec![0.0, 0.3, 0.0, 0.0, 0.0, 0.0, 0.26, 0.255, 0.185],
            [START, LANG, 5] => vec![0.0, 0.55, 0.0, 0.0, 0.0, 0.1125, 0.1125, 0.1125, 0.1125],
            [START, LANG, 6] => vec![0.0, 0.8, 0.0, 0.0, 0.0, 0.05, 0.05, 0.05, 0.05],
            [START, LANG, 3, 6 | 7] => vec![1.0; 9],
            _ => one_hot(9, END as usize),
        });
        let best = search(&mut model, &settings(3, 16)).unwrap();
        // ln(0.6 × 0.185)/4 = -0.550 against ln(0.6 × 0.3)/3 = -0.572 for [LANG, 3, END].
        assert_eq!(best.tokens, [LANG, 3, 8, END]);
    }

    #[test]
    fn beams_that_end_on_one_step_take_the_spare_continuations_in_turn() {
        // The six best continuations of [LANG, 3], [LANG, 5] and [LANG, 6] are [LANG, 3, 7],
        // [LANG, 5, END], [LANG, 3, END], [LANG, 3, 8], [LANG, 3, 5] and one of [LANG, 5]'s. The
        // two that end give their places to the fourth and the fifth, one each.
        let mut model = Table::new(9, |beam| match beam {
            [START] => vec![1.0; 9],
            [START, LANG] => vec![0.0, 0.0, 0.0, 0.5, 0.0, 0.45, 0.05, 0.0, 0.0],
            [START, LANG, 3] => vec![0.0, 0.26, 0.0, 0.0, 0.0, 0.2, 0.0, 0.3, 0.24],
            [START, LANG, 5] => vec![0.0, 0.3, 0.0, 0.0, 0.0, 0.175, 0.175, 0.175, 0.175],
            [START, LANG, 6] | [START, LANG, 3, 7 | 8] => vec![1.0; 9],
            _ => one_hot(9, END as usize),
        });
        let best = search(&mut model, &settings(3, 16)).unwrap();
        // The fifth ends next: ln(0.5 × 0.2)/4 = -0.576 against ln(0.45 × 0.3)/3 = -0.667 for
        // [LANG, 5, END], the best of the others.
        assert_eq!(best.tokens, [LANG, 3, 5, END]);
    }

    #[test]
    fn of_equal_scores_the_hypothesis_recorded_first_wins() {
        let mut model = Table::new(9, |beam| match beam {
            [START] => vec![1.0; 9],
            [START, LANG] => vec![0.0, 0.0, 0.0, 0.5, 0.0, 0.5, 0.0, 0.0, 0.0],
            _ => one_hot(9, END as usize),
        });
        // [LANG, 3, END] and [LANG, 5, END] end on the same step with the same score.
        assert_eq!(search(&mut model, &settings(2, 16)).unwrap().tokens, [LANG, 3, END]);
    }

    #[test]
    fn the_length_limit_counts_the_prefix_and_leaves_the_sentence_unended() {
        let mut model = Table::new(5, |_| one_hot(5, 3));
        let best = search(&mut model, &settings(2, 6)).unwrap();
        assert_eq!(best.tokens, [LANG, 3, 3, 3, 3, 3]);
        assert_eq!(model.calls.len(), 6);
    }

    #[test]
    fn an_ended_beam_is_replaced_and_the_search_goes_on_until_enough_ended() {
        // After [LANG, 3] the end is likeliest (0.6), and [LANG, 3, 4, END] exists too.
        let mut model = Table::new(6, |beam| match beam {
            [START] => vec![1.0; 6],
            [START, LANG] => one_hot(6, 3),
            [START, LANG, 3] => vec![0.0, 0.6, 0.0, 0.0, 0.0, 0.4],
            _ => one_hot(6, END as usize),
        });
        let best = search(&mut model, &settings(2, 16)).unwrap();
        // ln(0.6)/3 = -0.170 against ln(0.4)/4 = -0.229: the shorter one wins, after both ended.
        assert_eq!(best.tokens, [LANG, 3, END]);
        assert!((best.score - 0.6f32.ln() / 3.0).abs() < 1e-4);
        assert_eq!(model.calls.len(), 4);
    }

    #[test]
    fn a_hypothesis_that_ends_later_wins_when_its_score_per_token_is_higher() {
        // After [LANG, 3] the end and 5 are as likely, and [LANG, 3, 5] surely ends next.
        let mut model = Table::new(6, |beam| match beam {
            [START] => vec![1.0; 6],
            [START, LANG] => one_hot(6, 3),
            [START, LANG, 3] => vec![0.0, 0.5, 0.0, 0.0, 0.0, 0.5],
            _ => one_hot(6, END as usize),
        });
        let best = search(&mut model, &settings(2, 16)).unwrap();
        // ln(0.5)/4 = -0.173 against ln(0.5)/3 = -0.231 for [LANG, 3, END], which ended first.
        assert_eq!(best.tokens, [LANG, 3, 5, END]);
        assert!((best.score - 0.5f32.ln() / 4.0).abs() < 1e-4, "{}", best.score);
    }
}
