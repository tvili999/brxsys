//! The files of the sample merge requests.

use crate::diff::{Content, File};

const SUMMARY: &str = "\
import { formatMoney } from '../format/money'
import { formatDate } from './oldDates'
import type { Basket } from './types'

/** What the basket's summary shows. */
export interface Summary {
  items: number
  total: string
  shipping: string
}

export function countItems(basket: Basket): number {
  return basket.lines.reduce((sum, line) => sum + line.quantity, 0)
}

export function totalOf(basket: Basket): number {
  const lines = basket.lines.reduce((sum, line) => sum + line.price * line.quantity, 0)
  return lines + basket.shippingPrice
}

export function isEmpty(basket: Basket): boolean {
  return countItems(basket) === 0
}

export function summarize(basket: Basket): Summary {
  return {
    items: countItems(basket),
    total: formatMoney(totalOf(basket)),
    shipping: formatDate(basket.shippedAt),
  }
}
";

const DELIVERY: &str = "\
/** The day an order arrives, when it's shipped on `shippedAt`. */
export function deliveryDate(shippedAt: Date, workdays: number): Date {
  const date = new Date(shippedAt)
  let left = workdays
  while (left > 0) {
    date.setDate(date.getDate() + 1)
    if (!isWeekend(date)) left -= 1
  }
  return date
}

function isWeekend(date: Date): boolean {
  return date.getDay() === 0 || date.getDay() === 6
}
";

const OLD_DATES: &str = "\
export function formatDate(date: Date): string {
  return date.toISOString().slice(0, 10)
}
";

const MONEY: &str = "\
/** Writes an amount in cents. */
export function formatMoney(cents: number): string {
  const amount = (cents / 100).toFixed(2)
  return `${amount} EUR`
}
";

/// Applies changes that must all be possible.
fn change(text: &str, changes: &[(&str, &str)]) -> String {
    changes.iter().fold(text.to_owned(), |text, (from, to)| {
        assert!(text.contains(from), "{from} isn't in the sample");
        text.replacen(from, to, 1)
    })
}

fn changed(path: &str, old: &str, changes: &[(&str, &str)]) -> File {
    File::new(path, Some(old), Some(&change(old, changes)))
}

/// One of every kind of change, in two versions.
pub fn basket(version: u8) -> Vec<File> {
    let days = if version == 1 {
        "2"
    } else {
        "DELIVERY_WORKDAYS"
    };
    let delivery = format!("    delivery: deliveryDate(basket.shippedAt, {days}),\n  }}");
    let summary = changed(
        "src/basket/summary.ts",
        SUMMARY,
        &[
            ("../format/money", "../shared/money"),
            (
                "{ formatDate } from './oldDates'",
                "{ deliveryDate } from './delivery'",
            ),
            ("  shipping: string", "  delivery: Date"),
            (
                "    shipping: formatDate(basket.shippedAt),\n  }",
                &delivery,
            ),
        ],
    );
    let money = changed(
        "src/shared/money.ts",
        MONEY,
        &[("`${amount} EUR`", "`€${amount}`")],
    );
    let lock = |version| format!("lockfileVersion: '9.0'\n\npackages:\n\n  dates@{version}:\n");
    let mut files = vec![
        File::new(
            "docs/Delivery – öffentliche notes.md",
            None,
            Some("# Delivery\n\nOrders arrive in *two* workdays.\n"),
        ),
        File::new("pnpm-lock.yaml", Some(&lock("1.0.0")), Some(&lock("1.1.0"))).generated(),
        File::new("public/truck.png", None, Some("")).content(Content::Binary),
        File::new("src/basket/delivery.ts", None, Some(DELIVERY)),
        File::new("src/basket/oldDates.ts", Some(OLD_DATES), None),
        summary,
        money.renamed_from("src/format/money.ts"),
    ];
    if version == 1 {
        files.remove(0);
    }
    files
}

/// Many files: several pages of them, some without their diff.
pub fn catalog() -> Vec<File> {
    // Every tenth price goes up.
    let fixture = |raise: u32| -> String {
        (1..=4000)
            .map(|item| (item, item * 2 + if item % 10 == 0 { raise } else { 0 }))
            .map(|(item, price)| format!("{{\"item\": {item}, \"price\": {price}}}\n"))
            .collect()
    };
    let mut files = vec![
        File::new(
            "fixtures/catalog.jsonl",
            Some(&fixture(0)),
            Some(&fixture(1)),
        )
        .content(Content::TooLarge),
    ];
    files.extend((1..320).map(|item| {
        let path = format!("src/catalog/section-{:02}/item-{item:03}.ts", item / 20);
        let body: String = (1..=12)
            .map(|line| format!("  field{line}: {},\n", line * item))
            .collect();
        let old = format!("export const item = {{\n{body}}}\n");
        let new = old
            .replace("field6:", "price:")
            .replace("field7:", "stock:");
        let file = match item % 25 {
            0 => File::new(&path, None, Some(&new)),
            1 => File::new(&path, Some(&old), None),
            _ => File::new(&path, Some(&old), Some(&new)),
        };
        // As after GitLab's limit for the diffs of one merge request.
        file.content(if item > 300 {
            Content::Collapsed
        } else {
            Content::Text
        })
    }));
    files
}

pub fn banner() -> Vec<File> {
    vec![File::new(
        "src/Banner.tsx",
        Some("export const Banner = () => <p>Sale!</p>\n"),
        None,
    )]
}

pub fn uploads() -> Vec<File> {
    vec![changed(
        "src/uploads.rs",
        "pub const MAX_SIZE: usize = usize::MAX;\n",
        &[("usize::MAX", "10 * 1024 * 1024")],
    )]
}

/// Texts that are easy to show wrong: markup, a very long line, and no line break at the end.
pub fn handbook() -> Vec<File> {
    let long = "a very long line ".repeat(120);
    vec![
        changed(
            "guides/writing.md",
            "# Writing\n\nUse short sentences.\n\nThe end",
            &[
                (
                    "Use short sentences.\n",
                    &format!("Escape `<script>alert(\"&amp;\")</script>`.\n{long}\n\tTabs, too.\n"),
                ),
                ("The end", "The end."),
            ],
        ),
        File::new("guides/empty.md", None, Some("")),
    ]
}
