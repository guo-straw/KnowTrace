use super::*;
use chrono::{DateTime, Duration};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    id: String,
    text: String,
    expected: bool,
    activity: String,
    #[serde(default)]
    hard: bool,
    #[serde(default)]
    blind: bool,
    #[serde(default)]
    checks: BTreeSet<String>,
    miss_a: Option<BTreeSet<String>>,
    miss_c: Option<BTreeSet<String>>,
    evidence: Option<String>,
}

pub(super) fn matches(d: &Value, text: &str, activity: &str) -> bool {
    let trigger = d["trigger"].as_str().unwrap_or_default().trim();
    let exclude = d["exclude"].as_str().unwrap_or_default();
    d["activity"] == activity
        && !trigger.is_empty()
        && text.contains(trigger)
        && !exclude
            .split(['，', ',', '\n'])
            .map(str::trim)
            .any(|s| !s.is_empty() && text.contains(s))
}
pub(super) fn evaluate(
    d: &Value,
    rows: &Value,
    used: &mut BTreeSet<String>,
) -> Result<Value, String> {
    let samples: Vec<Sample> =
        serde_json::from_value(rows.clone()).map_err(|e| format!("验证集格式错误 {e}"))?;
    if samples.is_empty() {
        return Err("请提供验证集".into());
    }
    let (mut pos, mut neg, mut tp, mut fp, mut blind, mut valid, mut gain, mut loss) =
        (0, 0, 0, 0, 0, 0, 0, 0);
    let mut errors = vec![];
    let mut regressions = vec![];
    for s in samples {
        if s.id.trim().is_empty()
            || s.text.trim().is_empty()
            || !used.insert(s.id.trim().to_owned())
        {
            return Err(format!("事项 {} 缺少输入或曾用于提炼、验证", s.id));
        }
        let hit = matches(d, &s.text, &s.activity);
        if s.hard {
            if hit {
                errors.push(s.id.clone())
            }
        } else if s.expected {
            pos += 1;
            if hit {
                tp += 1
            }
        } else {
            neg += 1;
            if hit {
                fp += 1
            }
        }
        if !s.blind {
            continue;
        }
        blind += 1;
        if let (Some(a), Some(c)) = (s.miss_a, s.miss_c) {
            if s.checks.is_empty()
                || !a.is_subset(&s.checks)
                || !c.is_subset(&s.checks)
                || s.evidence.as_deref().unwrap_or("").trim().is_empty()
            {
                continue;
            }
            valid += 1;
            let added = c.difference(&a).collect::<Vec<_>>();
            if !added.is_empty() {
                regressions.push(json!({"id":s.id,"checks":added}))
            }
            if a.is_empty() && !c.is_empty() {
                loss += 1
            }
            if !a.is_empty() && c.is_empty() {
                gain += 1
            }
        }
    }
    let static_ok = pos >= 20
        && neg >= 20
        && tp * 10 >= (tp + fp) * 9
        && tp * 10 >= pos * 8
        && fp * 20 <= neg
        && errors.is_empty();
    let pass = static_ok
        && valid >= 15
        && valid * 10 >= blind * 9
        && gain > loss
        && regressions.is_empty();
    Ok(
        json!({"positive":pos,"negative":neg,"truePositive":tp,"falsePositive":fp,"errors":errors,"matchPassed":static_ok,
      "valid":valid,"blind":blind,"gain":gain,"loss":loss,"regressions":regressions,"passed":pass}),
    )
}

#[derive(Default)]
struct Group {
    n: i64,
    f: i64,
    z: i64,
    known_price: i64,
    known_wait: i64,
    sum: i64,
    high: i64,
    low_wait: Vec<i64>,
    high_wait: Vec<i64>,
    missing_cap: bool,
}
fn median2(mut values: Vec<i64>) -> i64 {
    let n = values.len();
    if n == 0 {
        return 0;
    }
    values.sort_unstable();
    values[(n - 1) / 2] + values[n / 2]
}
impl Group {
    fn coverage(&self) -> bool {
        self.n > 0
            && self.f + self.z > 0
            && (self.f + self.z) * 10 >= 9 * self.n
            && self.known_price * 10 >= 9 * self.n
            && self.known_wait * 10 >= 9 * self.n
    }
    fn add(&mut self, observed: Option<bool>, record: &Value) {
        self.n += 1;
        match observed {
            Some(true) => self.f += 1,
            Some(false) => self.z += 1,
            None => {}
        }
        let number = |key: &str| {
            record[key]
                .as_i64()
                .filter(|x| (0..=1_000_000_000).contains(x))
        };
        if let Some(cost) = number("cents") {
            self.known_price += 1;
            self.sum += cost;
            self.high += cost
        } else if let Some(cap) = number("maxCents") {
            self.high += cap
        } else {
            self.missing_cap = true
        }
        if let Some(wait) = number("ms") {
            self.known_wait += 1;
            self.low_wait.push(wait);
            self.high_wait.push(wait)
        } else {
            self.low_wait.push(0);
            self.high_wait.push(number("maxMs").unwrap_or(i64::MAX / 4))
        }
    }
    fn summary(&self) -> Value {
        json!({"n":self.n,"f":self.f,"z":self.z,"u":self.n-self.f-self.z,"costKnown":self.known_price,"waitKnown":self.known_wait,
      "knownCents":self.sum,"upperCents":(!self.missing_cap).then_some(self.high)})
    }
}
fn bounds(a: &Group, c: &Group, limits: &Value) -> Value {
    let denominator = a.n * c.n;
    let lower = 100 * (a.f * c.n - (c.n - c.z) * a.n);
    let upper = 100 * ((a.n - a.z) * c.n - c.f * a.n);
    let cost = c.high * a.n - a.sum * c.n;
    let latency = median2(c.high_wait.clone()) - median2(a.low_wait.clone());
    let covered = a.coverage() && c.coverage();
    let pass = covered
        && a.f + a.z + c.f + c.z >= 20
        && !c.missing_cap
        && lower >= limits["benefit"].as_i64().unwrap_or(100) * denominator
        && cost <= limits["cents"].as_i64().unwrap_or(0) * denominator
        && latency <= 2 * limits["ms"].as_i64().unwrap_or(0);
    json!({"a":a.summary(),"c":c.summary(),"covered":covered,"passed":pass,"lower":lower,"upper":upper,"denominator":denominator,
  "extraCents":(!c.missing_cap).then_some(cost),"extraMsTimesTwo":latency})
}

pub(super) fn outcomes(
    db: &Connection,
    project: &str,
    trial: &Value,
    now: DateTime<Utc>,
) -> Result<Value, String> {
    let start = trial["start"]
        .as_str()
        .ok_or("试点未启用")?
        .parse::<DateTime<Utc>>()
        .map_err(|e| e.to_string())?;
    let stop = start + Duration::days(14);
    let mut a = Group::default();
    let mut c = Group::default();
    let mut pending = 0;
    let mut unsubmitted = 0;
    let (head, count): (i64, i64) = db
        .query_row(
            "SELECT coalesce(max(seq),0),count(*) FROM task_events WHERE project_id=?1",
            [project],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    let mut evidence = vec![];
    for row in trial["roster"].as_array().ok_or("未确认名单")? {
        let task = row["id"].as_str().ok_or("任务编号缺失")?;
        let t = ProjectTask::read(db, project, task, true)?;
        let at = |e: &TaskEvent| e.occurred_at.parse::<DateTime<Utc>>().ok();
        let submitted = t
            .events
            .iter()
            .filter(|e| e.kind == "review_requested")
            .filter_map(at)
            .filter(|t| *t >= start && *t < stop)
            .min();
        let record = &trial["records"][task];
        let mut result = None;
        if let Some(t0) = submitted {
            let close = t0 + Duration::hours(168);
            let mut same = false;
            let mut last = 0;
            for event in &t.events {
                if at(event).is_some_and(|t| t >= t0 && t < close) {
                    last = last.max(event.seq);
                    if matches!(event.kind.as_str(), "returned" | "reopened")
                        && event.snapshot["detail"]["sameCause"] == true
                    {
                        same = true
                    }
                }
            }
            if now < close {
                pending += 1
            } else if record["through"].as_i64().is_some_and(|n| n >= last)
                && record["rework"].as_bool() == Some(same)
            {
                result = Some(same)
            }
        } else {
            unsubmitted += 1
        }
        evidence.push(json!({"task":task,"submitted":submitted,"rework":result}));
        if row["arm"] == "C" {
            c.add(result, record)
        } else {
            a.add(result, record)
        }
    }
    let mut output = bounds(&a, &c, &trial["limits"]);
    let allowed = output["passed"] == true
        && now >= stop + Duration::hours(168)
        && pending == 0
        && head == count;
    output["passed"] = json!(allowed);
    output["pending"] = json!(pending);
    output["unsubmitted"] = json!(unsubmitted);
    output["head"] = json!(head);
    output["continuous"] = json!(head == count);
    output["evidence"] = json!(evidence);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn different_omissions_block_despite_net_gain() {
        let items=(0..40).map(|i|json!({"id":i.to_string(),"text":if i<20{"abc"}else{"xyz"},"expected":i<20,
     "activity":"review","blind":i<18,"checks":["X","Y"],"evidence":"人工评分","missA":if i<5{vec!["X"]}else{vec![]},"missC":if i==0{vec!["Y"]}else{vec![]}})).collect::<Vec<_>>();
        let report = evaluate(
            &json!({"activity":"review","trigger":"abc"}),
            &json!(items),
            &mut BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(report["gain"], 4);
        assert_eq!(report["valid"], 18);
        assert_eq!(report["regressions"][0]["checks"][0], "Y");
        assert_eq!(report["passed"], false);
    }
    #[test]
    fn unknown_price_bound_checked_without_rounding() {
        for (cap, allowed) in [(190, true), (191, false), (200, false)] {
            let (mut a, mut c) = (Group::default(), Group::default());
            for i in 0..12 {
                a.add(Some(i < 4), &json!({"cents":120,"ms":100}));
                c.add(
                    Some(false),
                    &if i == 11 {
                        json!({"maxCents":cap})
                    } else {
                        json!({"cents":130,"ms":100})
                    },
                );
            }
            let limits = json!({"cents":15,"ms":30,"benefit":5});
            assert_eq!(bounds(&a, &c, &limits)["passed"], allowed);
            c.known_wait -= 1;
            assert_eq!(bounds(&a, &c, &limits)["passed"], false);
        }
    }
}
