//! Emit a single, bounded unified hunk per file. Keeping the unchanged middle
//! inside the hunk avoids quadratic edit-distance work on untrusted text.

fn line(out: &mut String, prefix: char, raw: &str) {
    out.push(prefix);
    out.push_str(raw);
    if !raw.ends_with('\n') {
        out.push_str("\n\\ No newline at end of file\n");
    }
}

pub(super) fn append(out: &mut String, name: &str, old: Option<&str>, new: &str) {
    out.push_str(&format!("diff --git a/{name} b/{name}\n"));
    if old.is_none() {
        out.push_str("new file mode 100644\n--- /dev/null\n");
    } else {
        out.push_str(&format!("--- a/{name}\n"));
    }
    out.push_str(&format!("+++ b/{name}\n"));
    let a: Vec<_> = old.unwrap_or_default().split_inclusive('\n').collect();
    let b: Vec<_> = new.split_inclusive('\n').collect();
    let head = a.iter().zip(&b).take_while(|(l, r)| l == r).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let start = head.saturating_sub(3);
    let skip = tail.saturating_sub(3);
    let range = |n: usize| {
        let count = n - start - skip;
        let offset = start + usize::from(count > 0);
        format!("{offset},{count}")
    };
    out.push_str(&format!("@@ -{} +{} @@\n", range(a.len()), range(b.len())));
    for row in &a[start..head] {
        line(out, ' ', row);
    }
    for row in &a[head..a.len() - tail] {
        line(out, '-', row);
    }
    for row in &b[head..b.len() - tail] {
        line(out, '+', row);
    }
    for row in &a[a.len() - tail..a.len() - skip] {
        line(out, ' ', row);
    }
}
