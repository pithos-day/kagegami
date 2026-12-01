//! ローカル時刻を読む（Lua の `date()` と GLSL の `iDate`、#82）。

use std::time::{SystemTime, UNIX_EPOCH};

/// ローカル時刻。フィールドは Lua の `os.date("*t")` と同じ数え方（月・曜日・年内の日数は 1 から）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTime {
    pub year: i32,
    /// 1〜12。
    pub month: i32,
    /// 1〜31。
    pub day: i32,
    pub hour: i32,
    pub min: i32,
    /// 0〜60（うるう秒で 60）。
    pub sec: i32,
    /// 1〜7（日曜が 1）。
    pub wday: i32,
    /// 1〜366。
    pub yday: i32,
    pub isdst: bool,
    /// 1 秒未満の値（0 以上 1 未満）。
    pub frac: f64,
    /// UTC からのずれ（秒、東が正）。
    pub utcoff: i64,
}

/// UNIX 時刻（秒とナノ秒）をローカル時刻にする。変換できなければ `None`。
pub fn local_time_at(secs: i64, nanos: u32) -> Option<LocalTime> {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some(LocalTime {
        year: tm.tm_year + 1900,
        month: tm.tm_mon + 1,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        min: tm.tm_min,
        sec: tm.tm_sec,
        wday: tm.tm_wday + 1,
        yday: tm.tm_yday + 1,
        isdst: tm.tm_isdst > 0,
        frac: f64::from(nanos) / 1e9,
        utcoff: tm.tm_gmtoff as i64,
    })
}

/// 今のローカル時刻。
pub fn local_now() -> Option<LocalTime> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    local_time_at(now.as_secs() as i64, now.subsec_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1970-01-01 からの日数（先発グレゴリオ暦）。
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    #[test]
    fn local_fields_and_offset_rebuild_the_unix_time() {
        // TZ はプロセス全体の設定なので変えず、実行環境のタイムゾーンのまま確かめる。
        for secs in [
            0_i64,
            951_782_400,
            1_700_000_000,
            1_720_000_000,
            1_798_761_599,
            4_102_444_800,
        ] {
            let t = local_time_at(secs, 250_000_000).unwrap();
            let days = days_from_civil(t.year.into(), t.month.into(), t.day.into());
            let local =
                days * 86_400 + i64::from(t.hour) * 3600 + i64::from(t.min) * 60 + i64::from(t.sec);
            assert_eq!(local - t.utcoff, secs, "{t:?}");
            // 1970-01-01 は木曜日（wday = 5）。
            assert_eq!((days + 4).rem_euclid(7) + 1, i64::from(t.wday), "{t:?}");
            let jan1 = days_from_civil(t.year.into(), 1, 1);
            assert_eq!(days - jan1 + 1, i64::from(t.yday), "{t:?}");
            assert_eq!(t.frac, 0.25);
        }
    }

    #[test]
    fn fields_are_in_range() {
        let t = local_now().unwrap();
        assert!((1..=12).contains(&t.month), "{t:?}");
        assert!((1..=31).contains(&t.day), "{t:?}");
        assert!((0..=23).contains(&t.hour), "{t:?}");
        assert!((0..=59).contains(&t.min), "{t:?}");
        assert!((0..=60).contains(&t.sec), "{t:?}");
        assert!((1..=7).contains(&t.wday), "{t:?}");
        assert!((1..=366).contains(&t.yday), "{t:?}");
        assert!((0.0..1.0).contains(&t.frac), "{t:?}");
        assert!(t.utcoff.abs() <= 26 * 3600, "{t:?}");
    }
}
