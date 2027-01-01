//! The questions of `backbone check`. A program can tell whether an answer is right, so that two models
//! can be compared on one computer, and one model on two. They say nothing about long work.

use backbone_engines::llama::{self, Server};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

/// What it is about, the question, and every form of the right answer.
type Question = (&'static str, &'static str, &'static [&'static str]);

const PLAIN: [Question; 20] = [
    (
        "prices",
        "A shop sells pens in packs of 12 for 84 rupees, and single pens for 9 rupees. What is the lowest price for 31 pens?",
        &["231"],
    ),
    (
        "minutes",
        "A train leaves at 22:47 and arrives at 06:12 on the next day. How many minutes does it take?",
        &["445"],
    ),
    ("weekday", "1 March 2024 was a Friday. Which day of the week was 1 March 2025?", &["saturday"]),
    ("counting", "How many whole numbers from 1 to 200 can be divided by 6 but not by 4?", &["17"]),
    (
        "remainders",
        "What is the smallest positive number that leaves 2 when divided by 5, 3 when divided by 7, and 4 when divided by 9?",
        &["157"],
    ),
    (
        "seats",
        "Five people sit down in a row of five chairs. Ira and Jo do not want to sit next to each other. How many orders are there?",
        &["72"],
    ),
    (
        "lists",
        "What does this Python program print?\n\nx = [1, 2, 3, 4, 5, 6]\nprint(sum(a * b for a, b in zip(x[::2], x[1::2])))",
        &["44"],
    ),
    (
        "recursion",
        "What does this Python program print?\n\ndef f(n):\n    return n if n < 2 else f(n - 1) + 2 * f(n - 2)\nprint(f(9))",
        &["171"],
    ),
    (
        "default value",
        "What does this Python program print?\n\ndef add(x, seen=[]):\n    seen.append(x)\n    return len(seen)\nprint(add(1) + add(2) + add(3, []))",
        &["4"],
    ),
    (
        "SQL",
        "The column a of the table t holds 1, 2, NULL and 4. Which number does this give?\n\nSELECT COUNT(*) - COUNT(a) + SUM(a) FROM t WHERE a <> 2 OR a IS NULL;",
        &["6"],
    ),
    ("shell", "Which number does this print in bash?\n\nseq 1 20 | grep -v 1 | wc -l", &["9"]),
    (
        "runners",
        "Ravi finished a race before Sam and after Tom. Uma finished after Sam. Vik finished right before Tom. Nobody else ran. Who was third?",
        &["ravi"],
    ),
    (
        "liars",
        "Each of A, B and C either always tells the truth or always lies. A says: B lies. B says: C lies. C says: A and B both lie. Exactly one of them tells the truth. Which one?",
        &["b"],
    ),
    (
        "bill",
        "An order has 3 lamps at 450 each, 2 cables at 120 each and a desk at 3,200. The desk was sent back, and one of the lamps was free. At the end, 10% tax is added. What is the total?",
        &["1254"],
    ),
    (
        "table",
        "Name, city, age:\nAsha, Pune, 41\nBala, Delhi, 67\nChetan, Pune, 58\nDiya, Nagpur, 62\nEla, Pune, 36\nFarid, Pune, 59\nGita, Delhi, 23\nHari, Nagpur, 71\n\nWho is the second oldest person in Pune?",
        &["chetan"],
    ),
    (
        "download",
        "A file has 3 GiB. The line carries 50 megabits per second. How many seconds does the download take, rounded to a whole number?",
        &["515"],
    ),
    ("letters", "How often does the letter r appear in \"strawberry refrigerator\"?", &["7"]),
    (
        "clock",
        "How many degrees are between the two hands of a clock at 3:40? Give the smaller angle.",
        &["130"],
    ),
    (
        "fault",
        "This should give the mean of a list. Which line has the fault?\n\n1 def mean(xs):\n2     total = 0\n3     for x in xs:\n4         total = x\n5     return total / len(xs)",
        &["4"],
    ),
    (
        "Hindi",
        "What does the Hindi word \u{92a}\u{941}\u{938}\u{94d}\u{924}\u{915}\u{93e}\u{932}\u{92f} mean in English? One word.",
        &["library"],
    ),
];

/// Drawn by `assets/draw.py`.
const PICTURES: [(&[u8], Question); 5] = [
    (
        include_bytes!("../assets/check.png"),
        (
            "date",
            "On which date is the invoice due?",
            &["14 january", "january 14", "14th january", "january 14th"],
        ),
    ),
    (
        include_bytes!("../assets/bars.png"),
        ("chart", "Which month has the second highest bar?", &["jun", "june"]),
    ),
    (
        include_bytes!("../assets/receipt.png"),
        ("receipt", "Multiply number and price in each row. Which item has the highest result?", &["rice"]),
    ),
    (
        include_bytes!("../assets/shapes.png"),
        ("shapes", "How many circles are in the picture?", &["7", "seven"]),
    ),
    (
        include_bytes!("../assets/window.png"),
        ("window", "Which error code does the window show?", &["0x80070070", "80070070"]),
    ),
];

const FORM: &str = "\n\nWork it out first if you need to. End with a line that starts with \"Answer:\" and holds only the answer.";
/// Room for the work and the answer.
const LONGEST: u32 = 1024;
/// A slow computer does not have to finish.
const TIME: Duration = Duration::from_secs(60 * 60);

pub struct Outcome {
    pub text: String,
    /// Of the plain questions. None at all is a sign that something is broken.
    pub plain: usize,
}

/// Asks everything, and says on the screen how far it is.
pub fn ask(server: &mut Server) -> Result<Outcome, String> {
    let (begin, mut lines, mut right) = (Instant::now(), String::new(), [0usize; 3]);
    let (mut tokens, mut seconds, mut asked) = (0.0, 0.0, 0);
    let pictures = PICTURES.iter().map(|(picture, q)| (1, Some(*picture), q));
    for (group, picture, (about, question, answers)) in PLAIN.iter().map(|q| (0, None, q)).chain(pictures) {
        if begin.elapsed() > TIME {
            break;
        }
        let question = format!("{question}{FORM}");
        let message = match picture {
            Some(picture) => llama::image_message(picture, &question)?,
            None => json!({ "role": "user", "content": question }),
        };
        let (start, limit) = (Instant::now(), server.thinking().room_for(LONGEST));
        let reply = server.chat(&[message], Some(limit), &mut |_| {});
        let (good, said) = match &reply {
            Ok(r) => {
                tokens += f64::from(r.tokens);
                seconds += f64::from(r.tokens) / r.tokens_per_second.max(0.001);
                let cut = if r.cut_off { " (not finished)" } else { "" };
                (is_right(&r.text, answers), format!("{}{cut}", last_words(&r.text)))
            }
            Err(e) => (false, e.clone()),
        };
        let wanted = (!good).then_some(answers[0]);
        (asked, right[group]) = (asked + 1, right[group] + usize::from(good));
        line(&mut lines, asked, about, good, start, &said, wanted);
        still_there(server, &lines, &reply.err())?;
    }
    for (about, messages, check) in with_tools() {
        if begin.elapsed() > TIME {
            break;
        }
        let (start, limit) = (Instant::now(), server.thinking().room_for(LONGEST));
        let reply = server.with_tools(&messages, &tools(), limit);
        let (good, said) = match &reply {
            Ok(message) => {
                let call = &message["tool_calls"][0]["function"];
                let words = message["content"].as_str().unwrap_or_default();
                let said = match call["name"].as_str() {
                    Some(name) => format!("{name} {}", call["arguments"].as_str().unwrap_or_default()),
                    None => last_words(words),
                };
                (check(message), said)
            }
            Err(e) => (false, e.clone()),
        };
        (asked, right[2]) = (asked + 1, right[2] + usize::from(good));
        line(&mut lines, asked, about, good, start, &said, None);
        still_there(server, &lines, &reply.err())?;
    }
    let all = PLAIN.len() + PICTURES.len() + with_tools().len();
    let mut text = format!(
        "Right: {} of {all}. Plain {} of {}, about pictures {} of {}, with tools {} of {}.\n",
        right.iter().sum::<usize>(),
        right[0],
        PLAIN.len(),
        right[1],
        PICTURES.len(),
        right[2],
        with_tools().len()
    );
    if asked < all {
        let _ = writeln!(text, "Stopped after an hour, with {asked} of {all} asked.");
    }
    let _ = writeln!(
        text,
        "{tokens:.0} tokens at {:.1} per second without tools, {:.0} s in all\n\n{lines}",
        tokens / seconds.max(0.001),
        begin.elapsed().as_secs_f64()
    );
    Ok(Outcome { text, plain: right[0] })
}

fn line(
    lines: &mut String,
    number: usize,
    about: &str,
    good: bool,
    start: Instant,
    said: &str,
    wanted: Option<&str>,
) {
    let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect();
    let wanted = wanted.map_or(String::new(), |w| format!(" (right: {w})"));
    let mark = if good { "right" } else { "WRONG" };
    let line =
        format!("{number:>2} {mark} {:>6.1} s  {about}: {said}{wanted}", start.elapsed().as_secs_f64());
    eprintln!("  {line}");
    let _ = writeln!(lines, "{line}");
}

/// One refused question is a wrong answer. An engine that ended answers none of the others.
fn still_there(server: &mut Server, lines: &str, problem: &Option<String>) -> Result<(), String> {
    match problem {
        Some(e) if !server.running() => Err(format!("{lines}\nThe engine ended: {e}")),
        _ => Ok(()),
    }
}

/// What stands behind the last "Answer", or else the last line.
fn last_words(text: &str) -> String {
    let at = text.to_ascii_lowercase().rfind("answer").map(|at| at + "answer".len());
    let after = at.map(|at| text[at..].trim_start_matches(|c: char| !c.is_alphanumeric() && c != '-'));
    match after.filter(|a| !a.is_empty()) {
        Some(after) => after.lines().next().unwrap_or_default().trim().into(),
        None => text.trim().lines().last().unwrap_or_default().trim().into(),
    }
}

fn is_right(text: &str, answers: &[&str]) -> bool {
    let words = |text: &str| -> Vec<String> {
        let clean = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).replace(',', "").to_lowercase();
        text.split_whitespace().map(clean).filter(|w| !w.is_empty()).collect()
    };
    let same = |a: &String, b: &String| {
        a == b || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(a), Ok(b)) if (a - b).abs() < 1e-9)
    };
    let said = words(&last_words(text));
    answers.iter().map(|a| words(a)).any(|right| {
        // "B and C" holds the right answer and is wrong.
        let plain = !said.iter().any(|w| ["and", "or", "not"].contains(&w.as_str()));
        let found = said.windows(right.len()).any(|w| w.iter().zip(&right).all(|(a, b)| same(a, b)));
        plain && found && said.len() <= right.len() + 4
    })
}

fn tools() -> Value {
    let tool = |name: &str, about: &str, properties: Value, required: &[&str]| {
        json!({ "type": "function", "function": { "name": name, "description": about,
            "parameters": { "type": "object", "properties": properties, "required": required } } })
    };
    json!([
        tool(
            "get_weather",
            "The weather in a city now",
            json!({ "city": { "type": "string" }, "unit": { "type": "string", "enum": ["celsius", "fahrenheit"] } }),
            &["city", "unit"]
        ),
        tool(
            "set_timer",
            "Starts a timer",
            json!({ "minutes": { "type": "integer" }, "label": { "type": "string" } }),
            &["minutes", "label"]
        ),
        tool(
            "search_files",
            "Finds files in a folder by a pattern such as *.txt",
            json!({ "folder": { "type": "string" }, "pattern": { "type": "string" } }),
            &["folder", "pattern"]
        ),
    ])
}

type WithTools = (&'static str, Vec<Value>, fn(&Value) -> bool);

fn with_tools() -> [WithTools; 5] {
    let user = |text: &str| json!({ "role": "user", "content": text });
    let weather = |id: &str, city: &str| {
        json!({ "id": id, "type": "function", "function": { "name": "get_weather",
            "arguments": json!({ "city": city, "unit": "celsius" }).to_string() } })
    };
    let result = |id: &str, degrees: i32| json!({ "role": "tool", "tool_call_id": id, "content": json!({ "degrees": degrees }).to_string() });
    let compare = || user("Is it warmer in Oslo or in Cairo now? Name only the city.");
    let calls = |calls: &[Value]| json!({ "role": "assistant", "content": "", "tool_calls": calls });
    [
        ("weather", vec![user("How warm is it in Pune now, in celsius?")], |m| {
            called(m, "get_weather").is_some_and(|a| has(&a["city"], "pune") && has(&a["unit"], "celsius"))
        }),
        ("timer", vec![user("Start a timer for one and a half hours and call it bread.")], |m| {
            called(m, "set_timer").is_some_and(|a| a["minutes"] == 90 && has(&a["label"], "bread"))
        }),
        ("files", vec![user("Which Python files are in the folder src?")], |m| {
            called(m, "search_files").is_some_and(|a| has(&a["folder"], "src") && has(&a["pattern"], ".py"))
        }),
        ("no tool needed", vec![user("What is 17 + 25? Answer with the number.")], |m| {
            m["tool_calls"][0].is_null() && has(&m["content"], "42")
        }),
        (
            "two results",
            vec![
                compare(),
                calls(&[weather("call1", "Oslo"), weather("call2", "Cairo")]),
                result("call1", -4),
                result("call2", 19),
            ],
            |m| m["tool_calls"][0].is_null() && has(&m["content"], "cairo"),
        ),
    ]
}

/// The arguments, when exactly this tool is called, and once.
fn called(message: &Value, name: &str) -> Option<Value> {
    let [call] = message["tool_calls"].as_array()?.as_slice() else { return None };
    (call["function"]["name"] == name).then_some(())?;
    serde_json::from_str(call["function"]["arguments"].as_str()?).ok()
}

fn has(value: &Value, part: &str) -> bool {
    value.as_str().is_some_and(|v| v.to_lowercase().contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_answer_is_known_in_every_usual_form() {
        for text in [
            "2 packs cost 168.\nAnswer: 231",
            "**Answer:** 231 rupees",
            "**Answer**: \u{20b9}231.",
            "The answer is 231.",
            "answer:\n\n`231`",
            "231",
            "Answer: 231.0",
        ] {
            assert!(is_right(text, &["231"]), "{text}");
        }
        assert!(is_right("Answer: 1,254 rupees", &["1254"]));
        assert!(is_right("Answer: 14 January.", &["14 january"]));
        for (text, right) in [
            ("Answer: 2310", "231"),
            ("First 231, but that is wrong.\nAnswer: 252", "231"),
            ("Answer: B and C", "b"),
            ("Answer: it is one of 1 2 3 4 5 6 7 8 9", "4"),
            ("", "231"),
            ("Answer:", "231"),
        ] {
            assert!(!is_right(text, &[right]), "{text}");
        }
    }

    #[test]
    fn a_call_needs_the_right_tool_and_arguments() {
        let call = |name: &str, arguments: Value| json!({ "tool_calls": [{ "function": { "name": name, "arguments": arguments.to_string() } }] });
        let [weather, timer, files, none, two] = with_tools();
        assert!(weather.2(&call("get_weather", json!({ "city": "Pune, India", "unit": "celsius" }))));
        assert!(!weather.2(&call("get_weather", json!({ "city": "Pune" }))));
        assert!(timer.2(&call("set_timer", json!({ "minutes": 90, "label": "Bread" }))));
        assert!(!timer.2(&call("set_timer", json!({ "minutes": "90", "label": "Bread" }))));
        assert!(files.2(&call("search_files", json!({ "folder": "src", "pattern": "**/*.py" }))));
        assert!(none.2(&json!({ "content": "42" })) && !none.2(&call("set_timer", json!({}))));
        assert!(two.2(&json!({ "content": "Cairo" })) && !two.2(&json!({ "content": "Oslo" })));
    }

    #[test]
    fn there_are_thirty_questions_with_pictures_that_can_be_read() {
        assert_eq!(PLAIN.len() + PICTURES.len() + with_tools().len(), 30);
        for (picture, (about, ..)) in PICTURES {
            assert!(llama::image_message(picture, "").is_ok(), "{about}");
        }
    }
}
