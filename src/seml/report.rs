//! One decoding and projection of simulator observations for both output formats.
//! Rates stay in [0, 1] until presentation. No observations means no estimate.

use serde::{de::DeserializeOwned, Deserialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn decode<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|err| invalid(err.to_string()))
}

fn invalid(reason: impl AsRef<str>) -> String {
    t!("seml_parse_result_failed", err = reason.as_ref()).to_string()
}

#[derive(Clone, Copy)]
pub(super) struct Rate {
    pub mean: f64,
    pub se: f64,
    pub n: i64,
}

impl Rate {
    fn summary(mean: f64, se: f64, n: i64) -> Result<Self, String> {
        if n <= 0 || !(0.0..=1.0).contains(&mean) || se < 0.0 {
            return Err(invalid("invalid refresh probability, error or sample size"));
        }
        Ok(Self { mean, se, n })
    }

    pub fn binomial(count: u32, total: u32) -> Option<Self> {
        if total == 0 {
            return None;
        }
        let mean = f64::from(count) / f64::from(total);
        Some(Self {
            mean,
            se: (mean * (1.0 - mean) / f64::from(total)).sqrt(),
            n: i64::from(total),
        })
    }
}

pub(super) struct Sample {
    pub count: u32,
    pub total: u32,
    pub rate: Option<Rate>,
}

impl Sample {
    fn new(count: u32, total: u32) -> Result<Self, String> {
        if count > total {
            return Err(invalid(format!("{count} events in {total} observations")));
        }
        Ok(Self {
            count,
            total,
            rate: Rate::binomial(count, total),
        })
    }
}

// Both position and survival results have one column per (wave, zombie type).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Column {
    pub wave_idx: u32,
    pub wave_length: i32,
    pub zombie_type: i32,
}

pub(super) struct Pos {
    pub repeat: u32,
    pub time_mode: bool,
    pub columns: Vec<Column>,
    pub stats: Vec<Position>,
    pub keys: BTreeSet<i32>,
}

pub(super) struct Position {
    pub sample: Sample,
    pub min: Option<f64>,
    pub max: Option<f64>,
    cumulative: BTreeMap<i32, Rate>,
}

impl Position {
    pub fn cumulative(&self, key: i32) -> Option<Rate> {
        // Leave the cells outside this column's observed range empty.
        if key > *self.cumulative.last_key_value()?.0 {
            return None;
        }
        self.cumulative.range(..=key).next_back().map(|(_, &r)| r)
    }
}

impl Pos {
    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Raw {
            repeat: u32,
            mode: String,
            columns: Vec<Column>,
            stats: Vec<Stat>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Stat {
            #[serde(rename = "aliveCount", alias = "arrivedCount")]
            count: u32,
            total_count: u32,
            #[serde(rename = "minX", alias = "minTick")]
            min: Option<f64>,
            #[serde(rename = "maxX", alias = "maxTick")]
            max: Option<f64>,
            histogram: BTreeMap<i32, u32>,
        }
        let raw: Raw = decode(json)?;
        if raw.columns.len() != raw.stats.len() {
            return Err(invalid("pos column count mismatch"));
        }
        let mut keys = BTreeSet::new();
        let mut stats = Vec::with_capacity(raw.stats.len());
        for st in raw.stats {
            let sample = Sample::new(st.count, st.total_count)?;
            let mut count = 0_u32;
            let mut cumulative = BTreeMap::new();
            for (key, n) in st.histogram {
                count = count
                    .checked_add(n)
                    .ok_or_else(|| invalid("pos histogram overflow"))?;
                if let Some(rate) = Rate::binomial(count, sample.total) {
                    keys.insert(key);
                    cumulative.insert(key, rate);
                }
            }
            if count != sample.count {
                return Err(invalid("pos histogram count mismatch"));
            }
            stats.push(Position {
                sample,
                min: st.min,
                max: st.max,
                cumulative,
            });
        }
        Ok(Self {
            repeat: raw.repeat,
            time_mode: raw.mode == "time",
            columns: raw.columns,
            stats,
            keys,
        })
    }
}

pub(super) struct Survive {
    pub repeat: u32,
    pub hit_thres: i32,
    pub columns: Vec<Column>,
    pub stats: Vec<Survival>,
}

pub(super) struct Survival {
    pub sample: Sample,
    pub hit_hp: Option<f64>,
    pub not_hit_hp: Option<f64>,
}

impl Survive {
    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            repeat: u32,
            hit_thres: i32,
            columns: Vec<Column>,
            stats: Vec<Stat>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Stat {
            hit_count: u32,
            total_count: u32,
            hit_hp_sum: f64,
            not_hit_hp_sum: f64,
        }
        let raw: Raw = decode(json)?;
        if raw.columns.len() != raw.stats.len() {
            return Err(invalid("survive column count mismatch"));
        }
        let average = |sum: f64, n| (n != 0).then(|| sum / f64::from(n));
        let mut stats = Vec::with_capacity(raw.stats.len());
        for st in raw.stats {
            let sample = Sample::new(st.hit_count, st.total_count)?;
            stats.push(Survival {
                hit_hp: average(st.hit_hp_sum, sample.count),
                not_hit_hp: average(st.not_hit_hp_sum, sample.total - sample.count),
                sample,
            });
        }
        Ok(Self {
            repeat: raw.repeat,
            hit_thres: raw.hit_thres,
            columns: raw.columns,
            stats,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Protection {
    pub row: usize,
    pub col: i32,
    pub is_cob: bool,
}

#[derive(Deserialize)]
pub(super) struct Action {
    pub wave: u32,
    pub desc: String,
}

pub(super) struct SmashRow {
    pub wave: u32,
    pub sample: Sample,
    pub by_row: [u32; 6],
    pub op_states: Vec<u8>,
}

impl SmashRow {
    /// A lane contributes to the whole wave's probability. All lanes share the denominator.
    pub fn contribution(&self, lane: usize) -> Option<Rate> {
        Rate::binomial(self.by_row[lane - 1], self.sample.total)
    }
}

pub(super) struct Smash {
    pub repeat: u32,
    pub protect_positions: Vec<Protection>,
    pub spawn_rows: Vec<usize>,
    pub actions: Vec<Action>,
    pub summary: Vec<SmashRow>,
    pub table: Vec<SmashRow>,
}

impl Smash {
    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            repeat: u32,
            protect_positions: Vec<Protection>,
            spawn_rows: Vec<usize>,
            action_infos: Vec<Action>,
            summary: Vec<Row>,
            table: Vec<Row>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            wave: u32,
            smashed_garg_count: u32,
            total_garg_count: u32,
            smashed_by_row: [u32; 6],
            #[serde(default)]
            op_states: Vec<u8>,
        }
        let raw: Raw = decode(json)?;
        if raw.spawn_rows.iter().any(|row| !(1..=6).contains(row)) {
            return Err(invalid("smash row outside the lawn"));
        }
        if raw
            .table
            .iter()
            .any(|r| r.op_states.len() != raw.action_infos.len())
        {
            return Err(invalid("smash action count mismatch"));
        }
        let rows = |items: Vec<Row>| {
            items
                .into_iter()
                .map(|r| {
                    let sample = Sample::new(r.smashed_garg_count, r.total_garg_count)?;
                    if raw
                        .spawn_rows
                        .iter()
                        .map(|&i| u64::from(r.smashed_by_row[i - 1]))
                        .sum::<u64>()
                        != u64::from(sample.count)
                    {
                        return Err(invalid("smash row counts disagree with total"));
                    }
                    Ok(SmashRow {
                        wave: r.wave,
                        sample,
                        by_row: r.smashed_by_row,
                        op_states: r.op_states,
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Self {
            repeat: raw.repeat,
            summary: rows(raw.summary)?,
            table: rows(raw.table)?,
            protect_positions: raw.protect_positions,
            spawn_rows: raw.spawn_rows,
            actions: raw.action_infos,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Estimate {
    pub mean: f64,
    pub se: f64,
}

pub(super) struct Explode {
    pub repeat: u32,
    pub waves: Vec<BlastWave>,
}

pub(super) struct BlastWave {
    pub start_tick: i64,
    pub actions: Vec<String>,
    // One row per tick: total, blast, hp loss, then blast above/same/below.
    pub ticks: Vec<[Estimate; 6]>,
}

impl BlastWave {
    pub fn end_tick(&self) -> i64 {
        self.start_tick + self.ticks.len() as i64 - 1
    }
}

impl Explode {
    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Raw {
            repeat: u32,
            waves: Vec<RawWave>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawWave {
            start_tick: i64,
            actions: Vec<String>,
            loss_infos: Vec<Loss>,
            loss_sum_sq: Vec<Squares>,
            rb: Option<Vec<Averaged>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Loss {
            hp_loss: f64,
            from_upper: f64,
            from_same: f64,
            from_lower: f64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Squares {
            hp: f64,
            total: f64,
            explode: f64,
            from_upper: f64,
            from_same: f64,
            from_lower: f64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Averaged {
            total_sq: f64,
            explode: f64,
            explode_sq: f64,
            from_upper: f64,
            from_upper_sq: f64,
            from_same: f64,
            from_same_sq: f64,
            from_lower: f64,
            from_lower_sq: f64,
        }

        let raw: Raw = decode(json)?;
        let repeat = raw.repeat;
        if repeat == 0 {
            return Err(invalid("explode requires at least one observation"));
        }
        let se = |sum, sq| super::stats::sample_standard_error(sum, sq, i64::from(repeat));
        let estimate = |sum, sq| Estimate {
            mean: sum / f64::from(repeat),
            se: se(sum, sq),
        };
        let mut waves = Vec::with_capacity(raw.waves.len());
        for wave in raw.waves {
            let len = wave.loss_infos.len();
            if wave.loss_sum_sq.len() != len || wave.rb.as_ref().is_some_and(|v| v.len() != len) {
                return Err(invalid("explode tick count mismatch"));
            }
            let mut ticks = Vec::with_capacity(len);
            for (i, (loss, sq)) in wave
                .loss_infos
                .into_iter()
                .zip(wave.loss_sum_sq)
                .enumerate()
            {
                // The simulator counts from the plant's view. A jack below the
                // plant (fromLower) blasts upwards. Only raw counts need scaling.
                let (blast, blast_sq, total_sq, above, same, below) = match &wave.rb {
                    Some(rb) => {
                        let r = &rb[i];
                        (
                            r.explode,
                            r.explode_sq,
                            r.total_sq,
                            estimate(r.from_lower, r.from_lower_sq),
                            estimate(r.from_same, r.from_same_sq),
                            estimate(r.from_upper, r.from_upper_sq),
                        )
                    }
                    None => (
                        (loss.from_lower + loss.from_same + loss.from_upper) * 300.0,
                        sq.explode,
                        sq.total,
                        estimate(loss.from_lower * 300.0, sq.from_lower),
                        estimate(loss.from_same * 300.0, sq.from_same),
                        estimate(loss.from_upper * 300.0, sq.from_upper),
                    ),
                };
                let hp = estimate(loss.hp_loss, sq.hp);
                let explode = estimate(blast, blast_sq);
                let total = Estimate {
                    mean: explode.mean + hp.mean,
                    se: se(blast + loss.hp_loss, total_sq),
                };
                ticks.push([total, explode, hp, above, same, below]);
            }
            waves.push(BlastWave {
                start_tick: wave.start_tick,
                actions: wave.actions,
                ticks,
            });
        }
        Ok(Self { repeat, waves })
    }
}

pub(super) struct Wave {
    pub number: u32,
    pub flag: bool,
    pub actions: String,
}

pub(super) enum WaveKind {
    Normal,
    Flag,
    Mixed,
}

/// Each vector of rates has one item per wave in input order and a final total.
/// The simulator computes that total before aggregation, retaining correlations.
pub(super) struct Refresh {
    pub repeat: u32,
    pub scene: String,
    pub waves: Vec<Wave>,
    pub averages: Vec<Rate>,
    pub rosters: Vec<(Vec<i32>, Vec<Rate>)>,
}

impl Refresh {
    pub fn wave_kind(&self) -> WaveKind {
        if self.waves.iter().all(|w| w.flag) {
            WaveKind::Flag
        } else if self.waves.iter().any(|w| w.flag) {
            WaveKind::Mixed
        } else {
            WaveKind::Normal
        }
    }

    pub fn read(json: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Raw {
            repeat: u32,
            scene: String,
            headers: Vec<Vec<String>>,
            cols: Vec<Col>,
            total: Col,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Col {
            // Only the total column lacks wave metadata.
            wave_num: Option<u32>,
            is_flag: Option<bool>,
            average_accident_rate: f64,
            average_accident_rate_se: f64,
            average_accident_rate_count: i64,
            rows: Vec<Roster>,
        }
        #[derive(Deserialize)]
        struct Roster {
            types: Vec<i32>,
            mean: f64,
            se: f64,
            count: i64,
        }

        let raw: Raw = decode(json)?;
        let n = raw.cols.len();
        if n == 0 || n != raw.headers.len() {
            return Err(invalid("refresh wave count mismatch"));
        }
        let mut waves = Vec::with_capacity(n);
        for (col, actions) in raw.cols.iter().zip(raw.headers) {
            let (Some(number), Some(flag)) = (col.wave_num, col.is_flag) else {
                return Err(invalid("missing refresh wave metadata"));
            };
            waves.push(Wave {
                number,
                flag,
                actions: actions.join(" "),
            });
        }

        // All waves share the same roster on each reroll. The average uses
        // independent rounds, while each roster's estimate uses rerolls.
        let mut averages = Vec::with_capacity(n + 1);
        let mut grouped: HashMap<Vec<i32>, Vec<Rate>> =
            HashMap::with_capacity(raw.total.rows.len());
        for (index, col) in raw.cols.into_iter().chain([raw.total]).enumerate() {
            averages.push(Rate::summary(
                col.average_accident_rate,
                col.average_accident_rate_se,
                col.average_accident_rate_count,
            )?);
            for row in col.rows {
                // The simulator serializes roster types in sorted order.
                let rates = grouped
                    .entry(row.types)
                    .or_insert_with(|| Vec::with_capacity(n + 1));
                if rates.len() != index || rates.first().is_some_and(|r| r.n != row.count) {
                    return Err(invalid("duplicate or inconsistent refresh roster"));
                }
                rates.push(Rate::summary(row.mean, row.se, row.count)?);
            }
        }
        let mut rosters: Vec<_> = grouped.into_iter().collect();
        if rosters.iter().any(|(_, rates)| rates.len() != n + 1) {
            return Err(invalid("missing refresh roster"));
        }
        rosters.sort_unstable_by(|(ak, a), (bk, b)| {
            b[n].mean.total_cmp(&a[n].mean).then_with(|| ak.cmp(bk))
        });
        Ok(Self {
            repeat: raw.repeat,
            scene: raw.scene,
            waves,
            averages,
            rosters,
        })
    }

    pub fn has_actions(&self) -> bool {
        self.waves.iter().any(|w| !w.actions.is_empty())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pogo {
    pub repeat: u32,
    pub start_tick: i64,
    pub wave_length: i32,
    pub ticks: Vec<PogoTick>,
}

#[derive(Deserialize)]
pub(super) struct PogoTick {
    pub tick: i64,
    ranges: [CobRanges; 3],
}

impl PogoTick {
    pub fn sampled(&self) -> bool {
        self.ranges.iter().any(|ranges| ranges.0.is_some())
    }

    pub fn rows(&self) -> [&CobRanges; 3] {
        // A cob targeting the row below the pogo collects the row above it.
        let [below, same, above] = &self.ranges;
        [above, same, below]
    }
}

#[derive(Deserialize)]
pub(super) struct Interval {
    pub min: i32,
    pub max: i32,
}

#[derive(Deserialize)]
pub(super) struct CobRanges(Option<Vec<Interval>>);

impl CobRanges {
    // Roof geometry can split the feasible landing coordinates into several
    // intervals. The CSV joins each endpoint separately in the same order.
    pub fn joined(&self, render: impl Fn(&Interval) -> String) -> String {
        match self.0.as_deref() {
            None => "ERR".into(),
            Some([]) => "-".into(),
            Some(ranges) => ranges.iter().map(render).collect::<Vec<_>>().join("|"),
        }
    }
}
