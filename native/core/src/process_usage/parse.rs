//! The text Linux answers with, read without touching the OS, so that every OS can test it.

/// The processor time a process has used and when it started, both in clock ticks: `utime` and
/// `stime` of `/proc/<pid>/stat`, the 14th and 15th fields, and `starttime`, the 22nd. The name
/// in parentheses may hold spaces and parentheses itself, so the fields after it are counted from
/// the last `)`.
pub fn proc_stat_times(text: &str) -> Option<(u64, u64)> {
    let (pid, rest) = text.split_once(char::is_whitespace)?;
    pid.parse::<std::num::NonZeroU32>().ok()?;
    let (_, fields) = rest.trim_start().strip_prefix('(')?.rsplit_once(')')?;
    // After the name: state (3), parent (4), ... utime (14), stime (15), ... starttime (22).
    let mut rest = fields.split_whitespace().skip(11);
    let user: u64 = rest.next()?.parse().ok()?;
    let system: u64 = rest.next()?.parse().ok()?;
    let started: u64 = rest.nth(6)?.parse().ok()?;
    Some((user.checked_add(system)?, started))
}

/// A line `<key>: <number> kB` of a `/proc` file, in bytes.
fn kib_line(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut words = line.strip_prefix(key)?.strip_prefix(':')?.split_whitespace();
        let kib: u64 = words.next()?.parse().ok()?;
        (words.next() == Some("kB")).then_some(kib.checked_mul(1024)?)
    })
}

/// The proportional set size of `/proc/<pid>/smaps_rollup`, in bytes.
pub fn pss(text: &str) -> Option<u64> {
    kib_line(text, "Pss")
}

/// The resident size of `/proc/<pid>/status` (`VmRSS`), in bytes.
pub fn rss(text: &str) -> Option<u64> {
    kib_line(text, "VmRSS")
}

/// The main memory's size and how much of it is used (`MemTotal` less `MemAvailable`) from
/// `/proc/meminfo`, in bytes.
pub fn meminfo(text: &str) -> (Option<u64>, Option<u64>) {
    let total = kib_line(text, "MemTotal").filter(|size| *size > 0);
    let used = total.zip(kib_line(text, "MemAvailable")).and_then(|(total, available)| total.checked_sub(available));
    (total, used)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processor_time_is_read_after_the_name() {
        let stat = "4242 (speech (x) 2) S 1 4242 4242 0 -1 4194560 100 0 0 0 1234 56 0 0 20 0 9 0 777 0 0";
        assert_eq!(proc_stat_times(stat), Some((1290, 777)));
        assert_eq!(proc_stat_times("1 (init) S 0 1 1 0 -1 0 0 0 0 0 nope 5 0 0 0 0 0 0 1"), None);
        assert_eq!(proc_stat_times("1 (init) S 0 1 1 0 -1 0 0 0 0 0 4 5 0 0 0 0 0 0"), None, "no start");
        assert_eq!(proc_stat_times("1 (short) S 0"), None);
        assert_eq!(proc_stat_times("no name at all"), None);
    }

    #[test]
    fn processor_time_requires_a_pid_and_parenthesized_name() {
        for prefix in [")", "(init)", "1 init)", "bad (init)", "0 (init)"] {
            let stat = format!("{prefix} S 1 2 3 4 5 6 7 8 9 10 11 12 16 17 18 19 20 21 22");
            assert_eq!(proc_stat_times(&stat), None, "{prefix}");
        }
    }

    #[test]
    fn processor_time_requires_a_valid_system_time_and_a_sum_that_fits() {
        let prefix = "1 (init) S 1 2 3 4 5 6 7 8 9 10";
        let stat = |user, system| format!("{prefix} {user} {system} 0 0 0 0 0 0 22");
        assert_eq!(proc_stat_times(&stat(u64::MAX - 1, "1")), Some((u64::MAX, 22)));
        assert_eq!(proc_stat_times(&stat(u64::MAX, "1")), None);
        assert_eq!(proc_stat_times(&stat(11, "bad")), None);
    }

    #[test]
    fn whitespace_between_processor_times_can_be_non_ascii() {
        let stat = "1 (init) S 1 2 3 4 5 6 7 8 9 10 11\u{3000}12 16 17 18 19 20 21 22";
        assert_eq!(proc_stat_times(stat), Some((23, 22)));
    }

    #[test]
    fn sizes_are_read_from_their_lines_in_kib() {
        let rollup = "55de-7fff ---p 00000000 00:00 0 [rollup]\nRss:  6288 kB\nPss:  1074 kB\nPss_Dirty: 396 kB\n";
        assert_eq!(pss(rollup), Some(1074 * 1024), "Pss, not Pss_Dirty");
        assert_eq!(rss("Name:\tspeech\nVmRSS:\t  136160 kB\nRssAnon:\t 8300 kB\n"), Some(136_160 * 1024));
        assert_eq!(rss("VmRSS: 12 MB\n"), None, "only kB is known");
        assert_eq!(pss(""), None);
    }

    #[test]
    fn sizes_use_the_first_valid_line_and_ignore_words_after_the_unit() {
        assert_eq!(pss("Pss\nPss: 2 kB"), Some(2048));
        assert_eq!(pss("Pss:\nPss: bad kB\nPss: 2 kB"), Some(2048));
        assert_eq!(pss("Pss: 1 kB\nPss: 2 kB"), Some(1024));
        assert_eq!(rss("VmRSS: 3 kB extra"), Some(3072));
        assert_eq!(pss("Pss:\u{3000}2\u{3000}kB"), Some(2048));
    }

    #[test]
    fn sizes_must_fit_in_bytes() {
        let largest_kib = u64::MAX / 1024;
        assert_eq!(pss(&format!("Pss: {largest_kib} kB")), Some(largest_kib * 1024));
        assert_eq!(pss(&format!("Pss: {} kB", largest_kib + 1)), None);
    }

    #[test]
    fn the_main_memory_in_use_is_its_size_less_what_is_available() {
        let text = "MemTotal:       32622180 kB\nMemFree:  1 kB\nMemAvailable:   22622180 kB\n";
        assert_eq!(meminfo(text), (Some(32_622_180 * 1024), Some(10_000_000 * 1024)));
        assert_eq!(meminfo("MemTotal: 1 kB\nMemAvailable: 2 kB"), (Some(1024), None));
        assert_eq!(meminfo("MemTotal: 1 kB\nMemAvailable: 1 kB"), (Some(1024), Some(0)));
        assert_eq!(meminfo("MemTotal: 100 kB\n"), (Some(100 * 1024), None));
        assert_eq!(meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), (None, None));
    }
}
