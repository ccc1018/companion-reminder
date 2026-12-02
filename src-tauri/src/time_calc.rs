//! 本地时区、多时间段调度与夏令时（DST）边界计算引擎。
//!
//! 参数化支持任意 `chrono::TimeZone`（生产环境使用 `chrono::Local`，
//! 测试环境可直接注入 `chrono_tz::America::New_York` 等真实夏令时时区做精确边界验证）。

use crate::models::RepeatMode;
use chrono::{DateTime, Days, MappedLocalTime, NaiveDate, NaiveDateTime, NaiveTime, Timelike, TimeZone};

pub const MAX_REMINDER_CONTENT_CHARS: usize = 280;
pub const MAX_DAILY_TIMES: usize = 12;

pub fn validate_content(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("提醒内容不能为空".into());
    }
    let char_count = trimmed.chars().count();
    if char_count > MAX_REMINDER_CONTENT_CHARS {
        return Err(format!(
            "提醒内容不能超过 {MAX_REMINDER_CONTENT_CHARS} 个字符（当前 {char_count} 字）"
        ));
    }
    Ok(trimmed.to_string())
}

pub fn parse_hhmm(raw: &str) -> Result<NaiveTime, String> {
    let s = raw.trim();
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 2 || parts[0].len() != 2 || parts[1].len() != 2 {
        return Err(format!("时间格式不正确（应为 HH:MM）：{s}"));
    }
    let h: u32 = parts[0]
        .parse()
        .map_err(|_| format!("无效的小时：{s}"))?;
    let m: u32 = parts[1]
        .parse()
        .map_err(|_| format!("无效的分钟：{s}"))?;
    NaiveTime::from_hms_opt(h, m, 0).ok_or_else(|| format!("时间超出 00:00–23:59 范围：{s}"))
}

/// 校验、去重并按升序排列同一天内的多个提醒时间点。
pub fn normalize_daily_times(times: &[String]) -> Result<Vec<String>, String> {
    if times.is_empty() {
        return Err("每天重复模式下请至少添加一个提醒时间".into());
    }
    let mut parsed: Vec<NaiveTime> = Vec::with_capacity(times.len());
    for raw in times {
        parsed.push(parse_hhmm(raw)?);
    }
    parsed.sort();
    parsed.dedup();
    if parsed.len() > MAX_DAILY_TIMES {
        return Err(format!("同一天最多支持添加 {MAX_DAILY_TIMES} 个提醒时间"));
    }
    Ok(parsed
        .into_iter()
        .map(|t| format!("{:02}:{:02}", t.hour(), t.minute()))
        .collect())
}

/// 在目标时区解析本地日历时间：
/// - 常规时刻：直接返回对应时刻；
/// - 夏令时回拨重叠（Fall Back，例如 01:30 出现两次）：稳定取第一次出现（earliest），避免单日触发两次；
/// - 夏令时春进跳变（Spring Forward，例如 02:30 不存在，时钟直接从 02:00 跳到 03:00）：
///   按分钟向后顺延找到跳变后的首个有效时刻（03:00），确保提醒不会在夏令时切换日静默丢失。
pub fn resolve_local_datetime<Tz: TimeZone>(
    tz: &Tz,
    date: NaiveDate,
    time: NaiveTime,
) -> Option<DateTime<Tz>> {
    let naive = NaiveDateTime::new(date, time);
    match tz.from_local_datetime(&naive) {
        MappedLocalTime::Single(dt) => Some(dt),
        MappedLocalTime::Ambiguous(earliest, _latest) => Some(earliest),
        MappedLocalTime::None => {
            for offset_min in 1..=180i64 {
                let candidate = naive + chrono::Duration::minutes(offset_min);
                match tz.from_local_datetime(&candidate) {
                    MappedLocalTime::Single(dt) => return Some(dt),
                    MappedLocalTime::Ambiguous(earliest, _) => return Some(earliest),
                    MappedLocalTime::None => continue,
                }
            }
            None
        }
    }
}

/// 解析单次提醒的本地时间字符串 `"YYYY-MM-DDTHH:MM"` 为 Unix 毫秒时间戳。
pub fn parse_once_local_in_tz<Tz: TimeZone>(tz: &Tz, once_local: &str) -> Result<i64, String> {
    let trimmed = once_local.trim();
    let naive = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M"))
        .map_err(|_| "请选择有效的提醒日期和时间（YYYY-MM-DDTHH:MM）".to_string())?;
    let resolved = resolve_local_datetime(tz, naive.date(), naive.time())
        .ok_or_else(|| "无法在当前时区解析该日期与时间".to_string())?;
    Ok(resolved.timestamp_millis())
}

/// 计算大于 `after_ms` 的下一次触发时间戳（Unix 毫秒）。
pub fn compute_next_trigger_in_tz<Tz: TimeZone>(
    tz: &Tz,
    repeat_mode: RepeatMode,
    once_local: Option<&str>,
    daily_times: &[String],
    after_ms: i64,
) -> Result<Option<i64>, String> {
    match repeat_mode {
        RepeatMode::Once => {
            let raw = once_local.ok_or_else(|| "单次提醒必须指定日期和时间".to_string())?;
            let target_ms = parse_once_local_in_tz(tz, raw)?;
            if target_ms > after_ms {
                Ok(Some(target_ms))
            } else {
                Ok(None)
            }
        }
        RepeatMode::Daily => {
            let normalized = normalize_daily_times(daily_times)?;
            let parsed_times: Vec<NaiveTime> = normalized
                .iter()
                .map(|s| parse_hhmm(s))
                .collect::<Result<Vec<_>, _>>()?;

            let ref_dt = tz
                .timestamp_millis_opt(after_ms)
                .single()
                .ok_or_else(|| "无效的基准时间戳".to_string())?;
            let base_date = ref_dt.date_naive();

            let mut best: Option<i64> = None;
            // 遍历今天及未来 2 个日历日，确保跨午夜及夏令时切换日均能准确命中最小未来槽位
            for day_offset in 0..=2u64 {
                let Some(date) = base_date.checked_add_days(Days::new(day_offset)) else {
                    continue;
                };
                for t in &parsed_times {
                    if let Some(dt) = resolve_local_datetime(tz, date, *t) {
                        let ms = dt.timestamp_millis();
                        if ms > after_ms {
                            best = Some(best.map_or(ms, |cur| cur.min(ms)));
                        }
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            Ok(best)
        }
    }
}

/// 判断给定时间戳在指定时区是否处于免打扰时段（支持跨午夜如 22:00–08:00）。
pub fn is_within_quiet_hours_in_tz<Tz: TimeZone>(
    tz: &Tz,
    ts_ms: i64,
    enabled: bool,
    start_hhmm: &str,
    end_hhmm: &str,
) -> bool {
    if !enabled {
        return false;
    }
    let (Ok(start), Ok(end)) = (parse_hhmm(start_hhmm), parse_hhmm(end_hhmm)) else {
        return false;
    };
    if start == end {
        return false;
    }
    let Some(dt) = tz.timestamp_millis_opt(ts_ms).single() else {
        return false;
    };
    let cur_mins = dt.hour() * 60 + dt.minute();
    let start_mins = start.hour() * 60 + start.minute();
    let end_mins = end.hour() * 60 + end.minute();

    if start_mins < end_mins {
        cur_mins >= start_mins && cur_mins < end_mins
    } else {
        cur_mins >= start_mins || cur_mins < end_mins
    }
}

pub fn local_date_key_in_tz<Tz: TimeZone>(tz: &Tz, ts_ms: i64) -> String {
    tz.timestamp_millis_opt(ts_ms)
        .single()
        .map(|dt| dt.date_naive().format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string())
}

pub fn format_time_hhmm_local(ts_ms: i64) -> String {
    chrono::Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}
