//! What the session did comes back into the conversation.

use super::*;

/// The conversation is told something of the session, whose last message ends with the line `said`.
async fn tell(agent: &Agent, id: i64, news: News, said: &str) {
    let said = format!("Well.\n{said}");
    agent.state.runs.voices.tell(&agent.db, id, 1, news, &said).await;
}

/// The news that were told, by their state.
fn states(events: &[Event]) -> Vec<&str> {
    let news = events.iter().filter(|event| event.kind == "session_news");
    news.map(|event| event.data.0["state"].as_str().unwrap()).collect()
}

/// The panel asks for an answer though the user said nothing.
async fn pause(agent: &Agent, id: i64) -> Event {
    end_turn(agent, id).await;
    reply(agent, id).await
}

/// Work that was passed on is told of when it's done, once, from a branch that knows all of it.
#[tokio::test]
async fn tells_that_the_work_is_done() {
    let agent = agent().await;
    let id = session(&agent, "teak").await;
    let _page = watch(&agent, id);
    ask(&agent, id, "say On it.¶===¶read teak.md").await;
    let first = asked("say On it.¶===¶read teak.md", true);
    acted(&agent, id).await;
    agent.ended(id).await;
    for _ in 0..500 {
        if !states(&stored(&agent, id).await).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let events = stored(&agent, id).await;
    assert_eq!(states(&events), ["done"]);
    let news = last(&events, "session_news");
    assert!(news["text"].as_str().unwrap().starts_with("got ["), "only the last reply: {news}");

    pause(&agent, id).await;
    let told = asked("News of the session", true);
    assert_ne!(name(&told), name(&first));
    assert!(json!(told.messages).to_string().contains("let me look"), "what the session did");
    let words = told.messages.last().unwrap().text();
    assert!(words.contains("The user said nothing since."), "{words}");
    assert!(words.contains("[News of the session: it finished its work.\nIts last message: got ["), "{words}");
    let events = stored(&agent, id).await;
    end_turn(&agent, id).await;
    assert_eq!(stored(&agent, id).await.len(), events.len(), "it was told");
}

/// The user said nothing, so nothing is passed on, and a message on its way isn't held.
#[tokio::test]
async fn passes_nothing_on_by_itself() {
    let agent = agent().await;
    let id = session(&agent, "cedar").await;
    let _page = watch(&agent, id);
    tell(&agent, id, News::Done, "say Fine.¶===¶more").await;
    let answer = pause(&agent, id).await;
    assert_eq!((answer.text(), &answer.data.0["message"]), ("Fine.", &Value::Null));
    assert!(!kinds(&stored(&agent, id).await).contains(&"action_started"));
    // Nor is there a failure when it says nothing.
    tell(&agent, id, News::Done, "hm").await;
    assert_eq!(pause(&agent, id).await.kind, "call_finished");
}

/// News that come while an answer is written, or that it was cut off with, are told by the next.
#[tokio::test]
async fn tells_what_came_meanwhile() {
    let agent = agent().await;
    let id = session(&agent, "maple").await;
    let _page = watch(&agent, id);
    say(&agent, id, "sleep 200").await;
    end_turn(&agent, id).await;
    tell(&agent, id, News::Failed("the maple fell".into()), "hang").await;
    assert_eq!(reply(&agent, id).await.text(), "slept");
    // The user talks before it's told.
    end_turn(&agent, id).await;
    ask(&agent, id, "say hello maple").await;
    let words = asked("say hello maple", true).messages.last().unwrap().text();
    let (_, news) = words.split_once("You: slept\n[It goes on:]").unwrap_or_else(|| panic!("{words}"));
    assert!(news.contains("[News of the session: its work failed: the maple fell."), "{words}");
    assert!(news.contains("Tell them the news of the session too"), "{words}");
    assert!(news.ends_with("say hello maple"), "{words}");
    let count = stored(&agent, id).await.len();
    end_turn(&agent, id).await;
    assert_eq!(stored(&agent, id).await.len(), count, "it was told");
}

/// A call that waits for an approval is told of, unless the user answered it before.
#[tokio::test]
async fn tells_of_an_approval() {
    let agent = agent().await;
    let id = session(&agent, "alder").await;
    let _page = watch(&agent, id);
    let approve = async || {
        for _ in 0..500 {
            if agent.state.runs.is_waiting(id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(states(&stored(&agent, id).await).last(), Some(&"approval"));
    };
    agent.send(id, "approve").await;
    approve().await;
    pause(&agent, id).await;
    let words = asked("waits for the user to approve", true).messages.last().unwrap().text();
    assert!(words.contains("on the screen: shared_list"), "{words}");
    agent.state.runs.stop(id);
    agent.ended(id).await;
    // Stopped, there's nothing to tell.
    let count = stored(&agent, id).await.len();
    end_turn(&agent, id).await;
    assert_eq!(kinds(&stored(&agent, id).await[count..]), Vec::<&str>::new());

    agent.send(id, "approve").await;
    approve().await;
    agent.state.runs.stop(id);
    agent.ended(id).await;
    for _ in 0..500 {
        if states(&stored(&agent, id).await).last() == Some(&"over") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let count = stored(&agent, id).await.len();
    end_turn(&agent, id).await;
    assert_eq!(stored(&agent, id).await.len(), count, "it was never told, and is over");
}

/// Nobody is told without the panel, or with the separate model, which gets no news either.
#[tokio::test]
async fn tells_only_who_talks_with_the_session() {
    let agent = agent().await;
    let id = session(&agent, "aspen").await;
    tell(&agent, id, News::Done, "say closed").await;
    let _page = watch(&agent, id);
    tell(&agent, id, News::Asks, "say open").await;
    prefer(&agent, json!({ "talk_with": "model" })).await;
    tell(&agent, id, News::Done, "say model").await;
    assert_eq!(states(&stored(&agent, id).await), ["asks"]);
    end_turn(&agent, id).await;
    assert!(!kinds(&stored(&agent, id).await).contains(&"call_started"));
    ask(&agent, id, "say hi").await;
    let kept = json!(request(&agent, id, Purpose::Reply).await).to_string();
    assert!(!kept.contains("News of the session"), "{kept}");
}
