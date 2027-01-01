//! The forms in which a program may ask for text: OpenAI's Chat Completions and Responses, and
//! Anthropic's Messages, which Claude Code speaks. The engine reads them all. Here is what it would
//! drop without a word, fetch from the internet or send in the wrong order.

use super::{Failure, incoming, read};
use backbone_engines::llama::Thinking;
use backbone_schemas::Ability;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Chat,
    Responses,
    Messages,
    /// How many tokens a request for [`Form::Messages`] has.
    Count,
}

/// A request of Backbone itself, whose limit is meant for the answer alone.
pub fn fit_own(body: &Value, model: &Thinking) -> Value {
    let mut body = body.clone();
    if let Some(limit) = body["max_tokens"].as_u64() {
        body["max_tokens"] = model.room_for(limit.try_into().unwrap_or(u32::MAX)).into();
    }
    Form::Chat.fit_thoughts(&mut body, model);
    body
}

impl Form {
    pub fn path(self) -> &'static str {
        match self {
            Form::Chat => "/v1/chat/completions",
            Form::Responses => "/v1/responses",
            Form::Messages => "/v1/messages",
            Form::Count => "/v1/messages/count_tokens",
        }
    }

    fn of_anthropic(self) -> bool {
        matches!(self, Form::Messages | Form::Count)
    }

    /// Reads and checks a request. Also returns what the model has to be able to do.
    pub fn read(self, body: &[u8]) -> Result<(Value, Ability), Failure> {
        let mut body = read(body)?;
        let mut parts = Parts::default();
        match self {
            Form::Chat => {
                for m in list(&body, "messages")? {
                    parts.check(self, &m["content"])?;
                }
            }
            Form::Messages | Form::Count => {
                for m in list(&body, "messages")? {
                    parts.check(self, &m["content"])?;
                    for block in m["content"].as_array().into_iter().flatten() {
                        // What a tool has answered.
                        parts.check(self, &block["content"])?;
                    }
                }
            }
            Form::Responses if body["input"].is_string() => {}
            Form::Responses => {
                for item in list(&body, "input")? {
                    parts.check(self, &item["content"])?;
                    parts.check(self, &item["output"])?;
                }
                // Programs send earlier thoughts back, some of them without the text. The engine
                // refuses those.
                let empty = |i: &Value| i["type"] == "reasoning" && !i["content"][0]["text"].is_string();
                body["input"].as_array_mut().expect("a list").retain(|i| !empty(i));
            }
        }
        // The engine puts these over the request, also over what was checked.
        if self != Form::Chat && !body["extra_params"].is_null() {
            return Err(Failure(400, "Backbone does not take extra_params".into()));
        }
        self.join_instructions(&mut body);
        Ok((body, if parts.has_pictures { Ability::Vision } else { Ability::Text }))
    }

    /// Qwen's models refuse a conversation with instructions in more than one place. Codex sends them in
    /// several messages, and some programs add more later. Those then count as said by the user.
    fn join_instructions(self, body: &mut Value) {
        let list = if self == Form::Responses { "input" } else { "messages" };
        let Some(messages) = body[list].as_array_mut() else { return };
        let instructs = |m: &Value| matches!(m["role"].as_str(), Some("system" | "developer"));
        let first = messages.iter().take_while(|m| instructs(m)).count();
        messages.iter_mut().skip(first).filter(|m| instructs(m)).for_each(|m| m["role"] = "user".into());
        if first == 0 || (first == 1 && self == Form::Chat) {
            return;
        }
        let texts: Vec<String> = messages.drain(..first).map(|m| text(&m["content"])).collect();
        let joined = texts.join("\n\n");
        match self {
            Form::Chat => messages.insert(0, json!({ "role": "system", "content": joined })),
            Form::Responses => {
                let own = body["instructions"].as_str().filter(|i| !i.is_empty());
                body["instructions"] = own.map_or(joined.clone(), |own| format!("{own}\n\n{joined}")).into();
            }
            Form::Messages | Form::Count => {
                let own = text(&body["system"]);
                let joined = if own.is_empty() { joined } else { format!("{own}\n\n{joined}") };
                body["system"] = joined.into();
            }
        }
    }

    /// The level of effort that a program wants for thoughts. `None` when it does not ask for any.
    fn wanted(self, body: &Value, model: &Thinking) -> Option<String> {
        let level = |at: &Value| at.as_str().map(String::from);
        match self {
            Form::Chat => level(&body["reasoning_effort"]),
            Form::Responses => level(&body["reasoning"]["effort"]),
            Form::Messages | Form::Count => {
                let asked = matches!(body["thinking"]["type"].as_str(), Some("enabled" | "adaptive"));
                let given = level(&body["output_config"]["effort"]);
                // Without a word about it, a model that always thinks would take its highest level.
                let usual = || if model.always.is_some() { "medium" } else { "" }.to_string();
                asked.then(|| given.unwrap_or_else(usual))
            }
        }
    }

    /// Asks the loaded model for thoughts in the way that it understands. A model that can do without
    /// does not think when nobody asks for it.
    pub fn fit_thoughts(self, body: &mut Value, model: &Thinking) {
        let wanted = self.wanted(body, model);
        let limits = ["max_tokens", "max_completion_tokens", "max_output_tokens"];
        let limit = limits.iter().find_map(|l| body[*l].as_u64()).map(|l| l.try_into().unwrap_or(u32::MAX));
        let effort = model.effort(wanted.as_deref(), limit);
        if effort.thinks && body["chat_template_kwargs"]["enable_thinking"].is_null() {
            if !body["chat_template_kwargs"].is_object() {
                body["chat_template_kwargs"] = json!({});
            }
            body["chat_template_kwargs"]["enable_thinking"] = true.into();
        }
        // "none" is a word that the engine itself understands.
        let silent = wanted.filter(|w| !effort.thinks && ["none", "off"].contains(&w.as_str()));
        let level = effort.level.filter(|l| !l.is_empty()).or(silent);
        let (outer, inner) = match self {
            Form::Chat => ("reasoning_effort", None),
            Form::Responses => ("reasoning", Some("effort")),
            Form::Messages | Form::Count => ("output_config", Some("effort")),
        };
        match (inner, level) {
            (None, Some(level)) => body[outer] = level.into(),
            (None, None) => _ = body.as_object_mut().map(|b| b.remove(outer)),
            (Some(inner), Some(level)) => {
                if !body[outer].is_object() {
                    body[outer] = json!({});
                }
                body[outer][inner] = level.into();
            }
            (Some(inner), None) => {
                let there = body.get_mut(outer).and_then(Value::as_object_mut);
                there.and_then(|o| o.remove(inner));
            }
        }
        let Some(most) = effort.most_tokens else { return };
        if self.of_anthropic() {
            body["thinking"] = json!({ "type": "enabled", "budget_tokens": most });
        } else if body["reasoning_budget_tokens"].is_null() && body["thinking_budget_tokens"].is_null() {
            body["thinking_budget_tokens"] = most.into();
        }
    }

    /// An error in the form that the program expects. `body` is one in OpenAI's form.
    pub fn error(self, status: u16, body: Value) -> Value {
        if !self.of_anthropic() {
            return body;
        }
        let e = &body["error"];
        let kind = match status {
            401 => "authentication_error",
            403 => "permission_error",
            404 => "not_found_error",
            413 => "request_too_large",
            429 => "rate_limit_error",
            503 => "overloaded_error",
            500.. => "api_error",
            _ => "invalid_request_error",
        };
        // Claude Code knows these words, and then makes the conversation shorter by itself.
        let message = match (e["type"].as_str(), &e["n_prompt_tokens"], &e["n_ctx"]) {
            (Some("exceed_context_size_error"), has, most) => {
                format!("prompt is too long: {has} tokens > {most} maximum")
            }
            _ => e["message"].as_str().unwrap_or("the engine failed").into(),
        };
        json!({ "type": "error", "error": { "type": kind, "message": message } })
    }

    /// The last event of an answer that broke off.
    pub fn last_event(self, failure: &Failure) -> String {
        match self {
            Form::Chat => format!("data: {}\n\n", failure.json()),
            Form::Responses => {
                let e =
                    json!({ "type": "error", "code": "server_error", "message": failure.1, "param": null });
                format!("event: error\ndata: {e}\n\n")
            }
            Form::Messages | Form::Count => {
                format!("event: error\ndata: {}\n\n", self.error(failure.0, failure.json()))
            }
        }
    }
}

/// The words of a message, which can be one text or several parts.
fn text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        parts => {
            let parts = parts.as_array().into_iter().flatten();
            parts.filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
        }
    }
}

fn list<'a>(body: &'a Value, name: &str) -> Result<&'a Vec<Value>, Failure> {
    let list = body[name].as_array().filter(|l| !l.is_empty());
    list.ok_or_else(|| Failure(400, format!("{name} is missing or empty")))
}

#[derive(Default)]
struct Parts {
    pictures: incoming::Pictures,
    has_pictures: bool,
}

impl Parts {
    /// Checks the parts of one message. A plain text has none.
    fn check(&mut self, form: Form, content: &Value) -> Result<(), Failure> {
        for part in content.as_array().into_iter().flatten() {
            let kind = part["type"].as_str().unwrap_or("none");
            let picture = match (form, kind) {
                (Form::Chat, "image_url") => part["image_url"]["url"]
                    .as_str()
                    .or(part["image_url"].as_str())
                    .unwrap_or_default()
                    .into(),
                (Form::Responses, "input_image") => part["image_url"].as_str().unwrap_or_default().into(),
                (Form::Messages | Form::Count, "image") => {
                    let source = &part["source"];
                    let text = |name: &str| source[name].as_str().unwrap_or_default();
                    match source["type"] == "base64" {
                        true => format!("data:{};base64,{}", text("media_type"), text("data")),
                        false => String::new(),
                    }
                }
                (Form::Chat, "text")
                | (Form::Responses, "input_text" | "output_text" | "reasoning_text" | "refusal")
                | (
                    Form::Messages | Form::Count,
                    "text" | "thinking" | "redacted_thinking" | "tool_use" | "tool_result" | "tool_reference",
                ) => continue,
                // The engine knows more types, and fetches links in some of them or drops them.
                _ => {
                    let e = match form {
                        Form::Chat => "parts of type text and image_url",
                        Form::Responses => "parts of type input_text and input_image",
                        Form::Messages | Form::Count => "text, pictures and the use of tools",
                    };
                    return Err(Failure(400, format!("Backbone reads {e}. This one has type {kind}")));
                }
            };
            // The engine would fetch a link from the internet.
            if !picture.starts_with("data:") {
                let e = match form.of_anthropic() {
                    true => "Backbone does not fetch pictures from links. Send the picture itself, as base64",
                    false => {
                        "Backbone does not fetch pictures from links. Send the picture itself as a data: URL"
                    }
                };
                return Err(Failure(400, e.into()));
            }
            self.pictures.add(&picture)?;
            self.has_pictures = true;
        }
        Ok(())
    }
}

/// Puts the events of an answer to [`Form::Messages`] in the order that Anthropic describes: each part
/// ends before the next one begins, and has a number of its own. The engine (b13815) ends all of them at
/// the end, and gives a text after thoughts or tools the number of an earlier part, so that programs lose
/// it (llama.cpp issue 35909).
#[derive(Default)]
pub struct Ordered {
    /// Bytes of an event that is not complete.
    rest: Vec<u8>,
    /// The part that is being written, by its kind and the engine's number.
    open: Option<(Kind, u64)>,
    /// Parts that have begun.
    parts: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Thoughts,
    Tool,
}

impl Ordered {
    /// Takes the next bytes of the engine and returns the events that are complete.
    pub fn sort(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.rest.extend_from_slice(bytes);
        let mut out = String::new();
        while let Some(end) = self.rest.windows(2).position(|w| w == b"\n\n") {
            let event: Vec<u8> = self.rest.drain(..end + 2).collect();
            self.event(&String::from_utf8_lossy(&event), &mut out);
        }
        out.into_bytes()
    }

    fn event(&mut self, event: &str, out: &mut String) {
        let data = event.lines().find_map(|l| l.strip_prefix("data: "));
        let Some(mut data) = data.and_then(|d| serde_json::from_str::<Value>(d).ok()) else {
            // A sign of life while a long question is read.
            return out.push_str(event);
        };
        let number = data["index"].as_u64().unwrap_or(0);
        match data["type"].as_str() {
            Some("content_block_start") => {
                let kind = match data["content_block"]["type"].as_str() {
                    Some("thinking") => Kind::Thoughts,
                    Some("tool_use") => Kind::Tool,
                    _ => Kind::Text,
                };
                // Begins with its first words, because the engine may name a number twice.
                if kind == Kind::Tool {
                    self.begin((kind, number), data["content_block"].take(), out);
                }
            }
            Some("content_block_delta") => {
                let (kind, empty) = match data["delta"]["type"].as_str() {
                    Some("thinking_delta") => (Kind::Thoughts, json!({ "type": "thinking", "thinking": "" })),
                    Some("text_delta") => (Kind::Text, json!({ "type": "text", "text": "" })),
                    Some("input_json_delta") => (Kind::Tool, Value::Null),
                    // An empty signature, which comes when thoughts end.
                    _ => return,
                };
                let goes_on = match self.open {
                    Some((open, n)) => open == kind && (kind != Kind::Tool || n == number),
                    None => false,
                };
                if !goes_on {
                    if kind == Kind::Tool {
                        return;
                    }
                    self.begin((kind, number), empty, out);
                }
                data["index"] = (self.parts - 1).into();
                write(out, &data);
            }
            Some("content_block_stop") => {}
            _ => {
                self.end(out);
                out.push_str(event);
            }
        }
    }

    fn begin(&mut self, part: (Kind, u64), block: Value, out: &mut String) {
        self.end(out);
        write(out, &json!({ "type": "content_block_start", "index": self.parts, "content_block": block }));
        self.open = Some(part);
        self.parts += 1;
    }

    fn end(&mut self, out: &mut String) {
        let Some((kind, _)) = self.open.take() else { return };
        let index = self.parts - 1;
        if kind == Kind::Thoughts {
            let delta = json!({ "type": "signature_delta", "signature": "" });
            write(out, &json!({ "type": "content_block_delta", "index": index, "delta": delta }));
        }
        write(out, &json!({ "type": "content_block_stop", "index": index }));
    }
}

fn write(out: &mut String, data: &Value) {
    let name = data["type"].as_str().unwrap_or_default();
    out.push_str(&format!("event: {name}\ndata: {data}\n\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";

    fn ask(form: Form, body: Value) -> Result<(Value, Ability), Failure> {
        form.read(body.to_string().as_bytes())
    }

    #[test]
    fn pictures_are_found_in_every_form() {
        let image = |source: Value| json!([{ "type": "image", "source": source }]);
        let own = image(json!({ "type": "base64", "media_type": "image/png", "data": PNG }));
        let link = image(json!({ "type": "url", "url": "https://example.com/a.png" }));
        let said = |content: Value| json!({ "messages": [{ "role": "user", "content": content }] });
        let tool = |content: Value| said(json!([{ "type": "tool_result", "content": content }]));
        for with in [said(own.clone()), tool(own)] {
            assert_eq!(ask(Form::Messages, with).unwrap().1, Ability::Vision);
        }
        for with in [said(link.clone()), tool(link)] {
            assert_eq!(ask(Form::Count, with).unwrap_err().0, 400);
        }
        assert_eq!(ask(Form::Messages, said("hi".into())).unwrap().1, Ability::Text);

        let input = |url: String, name: &str| json!({ "input": [{ "type": "x", name: [{ "type": "input_image", "image_url": url }] }] });
        for name in ["content", "output"] {
            let own = input(format!("data:image/png;base64,{PNG}"), name);
            assert_eq!(ask(Form::Responses, own).unwrap().1, Ability::Vision);
            let link = input("https://example.com/a.png".into(), name);
            assert_eq!(ask(Form::Responses, link).unwrap_err().0, 400);
        }
    }

    #[test]
    fn what_the_engine_would_drop_or_trust_is_refused() {
        let document = json!([{ "type": "document", "source": { "type": "text", "data": "x" } }]);
        let e = ask(Form::Messages, json!({ "messages": [{ "role": "user", "content": document }] }));
        assert!(e.unwrap_err().1.contains("type document"));
        let hidden = json!({ "input": "hi", "extra_params": { "messages": [] } });
        assert_eq!(ask(Form::Responses, hidden).unwrap_err().0, 400);
        assert_eq!(ask(Form::Responses, json!({ "input": [] })).unwrap_err().0, 400);
        assert_eq!(ask(Form::Messages, json!({})).unwrap_err().0, 400);
    }

    #[test]
    fn instructions_stand_once_at_the_beginning() {
        let m = |role: &str, text: &str| json!({ "role": role, "content": text });
        let parts = |role: &str, text: &str| json!({ "role": role, "content": [{ "type": "input_text", "text": text }] });
        let chat =
            |messages: Value| ask(Form::Chat, json!({ "messages": messages })).unwrap().0["messages"].clone();
        let usual = json!([m("system", "a"), m("user", "hi")]);
        assert_eq!(chat(usual.clone()), usual);
        let several = json!([m("system", "a"), m("developer", "b"), m("user", "hi"), m("system", "c")]);
        assert_eq!(chat(several), json!([m("system", "a\n\nb"), m("user", "hi"), m("user", "c")]));

        let input = json!([parts("developer", "b"), m("user", "hi")]);
        let (body, _) = ask(Form::Responses, json!({ "instructions": "a", "input": input })).unwrap();
        assert_eq!((&body["instructions"], &body["input"]), (&json!("a\n\nb"), &json!([m("user", "hi")])));
        let later = json!([m("user", "hi"), m("system", "c")]);
        let (body, _) = ask(Form::Messages, json!({ "system": "a", "messages": later })).unwrap();
        assert_eq!((&body["system"], &body["messages"][1]), (&json!("a"), &m("user", "c")));
    }

    #[test]
    fn thoughts_without_a_text_are_left_out() {
        let items = json!([
            { "type": "reasoning", "summary": [], "content": null, "encrypted_content": "" },
            { "type": "reasoning", "summary": [], "content": [{ "type": "reasoning_text", "text": "hm" }] },
            { "role": "user", "content": "hi" },
        ]);
        let (body, _) = ask(Form::Responses, json!({ "input": items })).unwrap();
        assert_eq!(body["input"].as_array().unwrap().len(), 2);
    }

    fn fitted(form: Form, mut body: Value, model: &Thinking) -> Value {
        body["messages"] = json!([{ "role": "user", "content": "hi" }]);
        body["input"] = "hi".into();
        let (mut body, _) = ask(form, body).unwrap();
        form.fit_thoughts(&mut body, model);
        body
    }

    #[test]
    fn a_model_gets_a_level_that_it_knows() {
        let levels = ["low", "high", "xhigh"].map(String::from).to_vec();
        let usual = Thinking { levels, always: None };
        let chat = |body| fitted(Form::Chat, body, &usual);
        assert_eq!(chat(json!({ "reasoning_effort": "medium" }))["reasoning_effort"], "high");
        assert_eq!(chat(json!({ "reasoning_effort": "low" }))["reasoning_effort"], "low");
        // The engine understands the first of these, and refuses the second for this model.
        assert_eq!(chat(json!({ "reasoning_effort": "none" }))["reasoning_effort"], "none");
        assert!(chat(json!({ "reasoning_effort": "minimal" })).get("reasoning_effort").is_none());
        let body = fitted(
            Form::Responses,
            json!({ "reasoning": { "effort": "medium", "summary": "auto" } }),
            &usual,
        );
        assert_eq!(body["reasoning"], json!({ "effort": "high", "summary": "auto" }));
        let message = |thinking: &str| {
            let wish = json!({ "thinking": { "type": thinking }, "output_config": { "effort": "medium" } });
            fitted(Form::Messages, wish, &usual)["output_config"].clone()
        };
        assert_eq!(message("adaptive"), json!({ "effort": "high" }));
        assert_eq!(message("disabled"), json!({}), "this model takes no level without thoughts");
    }

    #[test]
    fn a_model_that_always_thinks_is_told_to_be_brief() {
        let levels = ["low", "medium", "high", "xhigh"].map(String::from).to_vec();
        let always = Thinking { levels, always: Some(2048) };
        for wish in
            [json!({}), json!({ "reasoning_effort": "none" }), json!({ "reasoning_effort": "minimal" })]
        {
            let body = fitted(Form::Chat, wish, &always);
            assert_eq!(
                (&body["reasoning_effort"], &body["thinking_budget_tokens"]),
                (&json!("low"), &json!(2048))
            );
        }
        let body = fitted(Form::Responses, json!({}), &always);
        assert_eq!(body["reasoning"]["effort"], "low");
        assert_eq!(body["thinking_budget_tokens"], 2048);
        let body = fitted(Form::Messages, json!({}), &always);
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["thinking"], json!({ "type": "enabled", "budget_tokens": 2048 }));

        // Half of a short answer is for the answer itself. Backbone's own limits are for the answer alone.
        let short = fitted(Form::Chat, json!({ "max_tokens": 60 }), &always);
        assert_eq!((&short["max_tokens"], &short["thinking_budget_tokens"]), (&json!(60), &json!(30)));
        let own = fit_own(&json!({ "messages": [], "max_tokens": 512 }), &always);
        assert_eq!((&own["max_tokens"], &own["thinking_budget_tokens"]), (&json!(1024), &json!(512)));
        assert_eq!(
            fit_own(&json!({ "max_tokens": 512 }), &Thinking::default()),
            json!({ "max_tokens": 512 })
        );

        // Who asks gets what was asked for, and may set a limit.
        let body = fitted(Form::Chat, json!({ "reasoning_effort": "high" }), &always);
        assert!(body["reasoning_effort"] == "high" && body.get("thinking_budget_tokens").is_none());
        let body = fitted(Form::Chat, json!({ "thinking_budget_tokens": 100 }), &always);
        assert_eq!(body["thinking_budget_tokens"], 100);
        let own = json!({ "thinking": { "type": "enabled", "budget_tokens": 5000 } });
        let body = fitted(Form::Messages, own, &always);
        assert_eq!(
            (&body["output_config"]["effort"], &body["thinking"]["budget_tokens"]),
            (&json!("medium"), &json!(5000))
        );
    }

    #[test]
    fn a_model_thinks_when_it_is_asked_to() {
        let thinks = |form, body: Value| {
            fitted(form, body, &Thinking::default())["chat_template_kwargs"]["enable_thinking"].clone()
        };
        let yes = Value::Bool(true);
        assert_eq!(thinks(Form::Chat, json!({ "reasoning_effort": "low" })), yes);
        assert_eq!(thinks(Form::Responses, json!({ "reasoning": { "effort": "medium" } })), yes);
        assert_eq!(thinks(Form::Messages, json!({ "thinking": { "type": "adaptive" } })), yes);
        for (form, body) in [
            (Form::Chat, json!({})),
            (Form::Chat, json!({ "reasoning_effort": "none" })),
            (Form::Responses, json!({ "reasoning": { "effort": null } })),
            (Form::Messages, json!({ "thinking": { "type": "disabled" } })),
        ] {
            assert_eq!(thinks(form, body.clone()), Value::Null, "{body}");
        }
        let own = json!({ "reasoning_effort": "low", "chat_template_kwargs": { "enable_thinking": false } });
        assert_eq!(thinks(Form::Chat, own), Value::Bool(false));
    }

    /// The parts of an answer as `(number, kind, text)`. Fails when one begins before another has ended.
    fn parts(events: &str) -> Vec<(u64, String, String)> {
        let (mut out, mut open) = (Vec::<(u64, String, String)>::new(), None);
        for data in events.lines().filter_map(|l| l.strip_prefix("data: ")) {
            let v: Value = serde_json::from_str(data).unwrap();
            let index = v["index"].as_u64();
            match v["type"].as_str().unwrap() {
                "content_block_start" => {
                    assert_eq!((open, index), (None, Some(out.len() as u64)), "{events}");
                    open = index;
                    let kind = v["content_block"]["type"].as_str().unwrap().to_string();
                    out.push((index.unwrap(), kind, String::new()));
                }
                "content_block_delta" => {
                    assert_eq!(open, index, "{events}");
                    let d = &v["delta"];
                    let text = [&d["text"], &d["thinking"], &d["partial_json"]];
                    let text = text.iter().find_map(|t| t.as_str()).unwrap_or_default();
                    out.last_mut().unwrap().2 += text;
                }
                "content_block_stop" => {
                    assert_eq!(open.take(), index, "{events}");
                }
                _ => assert_eq!(open, None, "{events}"),
            }
        }
        out
    }

    #[test]
    fn the_parts_of_an_answer_come_one_after_the_other() {
        let start = |n: u64, kind: &str| json!({ "type": "content_block_start", "index": n, "content_block": { "type": kind } });
        let delta = |n: u64, kind: &str, name: &str, text: &str| json!({ "type": "content_block_delta", "index": n, "delta": { "type": kind, name: text } });
        let stop = |n: u64| json!({ "type": "content_block_stop", "index": n });
        // Two tools, and a text that has the number of the thoughts before it.
        let events = [
            json!({ "type": "message_start" }),
            start(0, "thinking"),
            delta(0, "thinking_delta", "thinking", "hm"),
            start(0, "text"),
            delta(0, "text_delta", "text", "I will \u{e9}"),
            delta(0, "text_delta", "text", " look"),
            start(1, "tool_use"),
            delta(1, "input_json_delta", "partial_json", "{\"a\""),
            delta(1, "input_json_delta", "partial_json", ":1}"),
            start(2, "tool_use"),
            delta(2, "input_json_delta", "partial_json", "{}"),
            delta(0, "text_delta", "text", "Done"),
            delta(0, "signature_delta", "signature", ""),
            stop(0),
            stop(1),
            stop(2),
            json!({ "type": "message_delta" }),
            json!({ "type": "message_stop" }),
        ];
        let mut stream = String::from(": still reading\n\n");
        events.iter().for_each(|e| write(&mut stream, e));
        let expected = [
            (0, "thinking", "hm"),
            (1, "text", "I will \u{e9} look"),
            (2, "tool_use", "{\"a\":1}"),
            (3, "tool_use", "{}"),
            (4, "text", "Done"),
        ]
        .map(|(n, kind, text)| (n, kind.to_string(), text.to_string()));
        // However the bytes arrive, also in the middle of a letter.
        for size in [1, 7, 100_000] {
            let mut order = Ordered::default();
            let sorted: Vec<u8> = stream.as_bytes().chunks(size).flat_map(|b| order.sort(b)).collect();
            let sorted = String::from_utf8(sorted).unwrap();
            assert_eq!(parts(&sorted), expected);
            assert!(sorted.starts_with(": still reading") && sorted.ends_with("\"message_stop\"}\n\n"));
        }
    }
}
