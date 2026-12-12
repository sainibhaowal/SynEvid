//! `generate-fixtures <dest_root>` — writes minimal/, rust_lib/,
//! ts_monorepo/ and git_complex/ under <dest_root>.
//! `generate-fixtures golden <golden_dir>` — writes real bincode golden
//! envelopes + receipts + BLAKE3 sums under <golden_dir>.

use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("golden") {
        let dest = args
            .get(2)
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("usage: generate-fixtures golden <golden_dir>"))?;
        tests_fixtures_gen::generate_golden_envelopes(&dest)?;
        println!("golden envelopes generated under {}", dest.display());
        return Ok(());
    }
    let dest = args.get(1).map(PathBuf::from).ok_or_else(|| {
        anyhow::anyhow!("usage: generate-fixtures <dest_root> | golden <golden_dir>")
    })?;
    tests_fixtures_gen::generate_all(&dest)?;
    println!("fixtures generated under {}", dest.display());
    Ok(())
}
