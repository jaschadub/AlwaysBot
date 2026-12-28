use chrono::{DateTime, Local, TimeZone};
use serde_json::{json, Value};

use super::draw::{draw, Drawn};
use super::maker::{self, Answer};
use super::*;
use crate::canvas::surface::{Shape, Slot};

fn noon() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap()
}

fn records() -> Value {
    json!([
        {"id": 3, "artist": "The Paper Kites Club", "title": "Low Tide", "year": 1971,
         "thumb": "https://i.discogs.com/a.jpeg", "worth": 24.5, "added": "2026-12-20"},
        {"id": 1, "artist": "Mara Quill", "title": "Brass Garden", "year": 1983,
         "thumb": "https://i.discogs.com/b.jpeg", "worth": 61, "added": "2026-12-27"},
        {"id": 2, "artist": "Nine Lanterns", "title": "Night Bus", "year": 1998,
         "thumb": "https://i.discogs.com/c.jpeg", "worth": null, "added": "2026-12-22"}
    ])
}

fn sample(rows: &Value, pieces: Vec<Piece>) -> Item {
    let rows = rows.as_array().unwrap().clone();
    Item::new("Test", Source::Sample { rows }, pieces)
}

fn drawn(item: &Item) -> Vec<(String, Slot)> {
    let Source::Sample { rows } = &item.source else {
        panic!("not a sample");
    };
    let parts = draw(item, &Value::Array(rows.clone()), noon());
    let named = parts
        .iter()
        .enumerate()
        .map(|(n, (label, slot))| (format!("p_{n}"), label.clone(), slot.clone()))
        .collect();
    let surface = crate::canvas::surface::Surface::new("s_test", "Test", named);
    surface.check().unwrap();
    parts
}

#[test]
fn data_without_pieces_gets_ones_that_suit_it() {
    let parts = drawn(&sample(&records(), Vec::new()));
    let Slot::Piece {
        piece: Drawn::Pictures { items, .. },
    } = &parts[0].1
    else {
        panic!("{parts:?}");
    };
    assert_eq!(items[0].title, "Low Tide");
    assert_eq!(items[0].detail, "The Paper Kites Club · 1971");

    let kinds = |rows: Value| {
        let rows: Vec<data::Record> = data::records(&rows, "");
        draw::design(&rows)[0].kind
    };
    assert_eq!(
        kinds(json!([{"category": "Fun", "spent": "$12.50", "limit": 40},
                     {"category": "Rent", "spent": "$900", "limit": 900}])),
        Kind::Budget
    );
    assert_eq!(
        kinds(json!([{"day": "2026-12-01", "weight": 80.1}, {"day": "2026-12-02", "weight": 80}])),
        Kind::Line
    );
    assert_eq!(
        kinds(
            json!([{"title": "Dentist", "date": "2026-12-30"}, {"title": "Gym", "date": "2026-12-31"}])
        ),
        Kind::Timeline
    );
    assert_eq!(
        kinds(json!([{"language": "Rust", "count": 9}, {"language": "C", "count": 2}])),
        Kind::Bars
    );
    assert_eq!(kinds(json!({"text": "Hello there"})), Kind::Quote);
}

#[test]
fn a_recipe_sorts_counts_and_forgives_names() {
    let mut item = sample(
        &records(),
        vec![
            Piece {
                picture: "cover".into(),
                title: "Title".into(),
                detail: "artist, added".into(),
                value: "worth".into(),
                money: "USD".into(),
                ..Piece::new(Kind::Pictures)
            },
            Piece {
                value: "worth".into(),
                how: How::Sum,
                money: "USD".into(),
                ..Piece::new(Kind::Number)
            },
        ],
    );
    item.sort = "-worth".into();
    let parts = drawn(&item);
    let Slot::Piece {
        piece: Drawn::Pictures { items, .. },
    } = &parts[0].1
    else {
        panic!("{parts:?}");
    };
    // The cover's field is called thumb. What has no worth comes last.
    let shown: Vec<_> = items.iter().map(|t| (&*t.title, &*t.badge)).collect();
    assert_eq!(
        shown,
        [
            ("Brass Garden", "$61"),
            ("Low Tide", "$24.50"),
            ("Night Bus", "")
        ]
    );
    assert_eq!(items[0].detail, "Mara Quill · Dec 27");
    assert!(
        matches!(&parts[1].1, Slot::Piece { piece: Drawn::Number { value, .. } } if value == "$85.50")
    );
    assert_eq!(parts[1].0, "Worth, all together");
    item.show = 1;
    assert!(
        matches!(&drawn(&item)[1].1, Slot::Piece { piece: Drawn::Number { value, .. } } if value == "$61")
    );
}

#[test]
fn a_budget_says_what_is_left_and_what_is_over() {
    let item = ready_made().pop().unwrap();
    let parts = drawn(&item);
    let Slot::Piece {
        piece: Drawn::Budget { items, total },
    } = &parts[0].1
    else {
        panic!("{parts:?}");
    };
    assert_eq!(
        (&*items[2].said, &*items[2].left),
        ("$236 of $200", "$36 over")
    );
    assert_eq!(total.left, "$473 left");
    // With nothing set aside, any spending is over.
    let bare = sample(
        &json!([{"category": "Fun", "spent": 5, "limit": 0}, {"category": "Fun", "spent": 1, "limit": 0}]),
        vec![Piece::new(Kind::Budget)],
    );
    assert!(
        matches!(&drawn(&bare)[0].1, Slot::Piece { piece: Drawn::Budget { items, .. } }
        if items.len() == 1 && items[0].said == "6 of 0" && items[0].share == 10.0)
    );
}

#[test]
fn holdings_add_up_with_how_they_changed() {
    let answer = json!([
        {"code": "BTC", "name": "Bitcoin", "worth": 110.0, "day_change": 10.0, "holding": "1 BTC"},
        {"code": "ETH", "name": "Ethereum", "worth": 90.0, "day_change": -10.0, "holding": "3 ETH"}
    ]);
    let item = holdings(Vec::new(), "EUR");
    let parts = draw(&item, &answer, noon());
    let Slot::Piece {
        piece: Drawn::Number { value, change, .. },
    } = &parts[0].1
    else {
        panic!("{parts:?}");
    };
    assert_eq!(value, "€200");
    assert!(change.unwrap().abs() < 1e-9);
    assert!(
        matches!(&parts[1].1, Slot::Chart { shape: Shape::Pie, points, .. } if points.len() == 2)
    );
    assert!(
        matches!(&parts[2].1, Slot::Piece { piece: Drawn::Cards { items, .. } }
        if items[0].detail == "1 BTC")
    );
}

#[test]
fn days_lines_dials_and_countdowns_are_drawn() {
    let rows = json!([
        {"day": "2026-12-28", "km": 5, "goal": 8}, {"day": "2026-12-27", "km": 3, "goal": 8},
        {"day": "2027-01-02", "km": 0, "goal": 8}, {"day": "2020-01-01", "km": 9, "goal": 8}
    ]);
    let kinds = [Kind::Calendar, Kind::Line, Kind::Dial, Kind::Countdown];
    let parts = drawn(&sample(&rows, kinds.map(Piece::new).to_vec()));
    let pieces: Vec<&Drawn> = parts
        .iter()
        .map(|(_, slot)| match slot {
            Slot::Piece { piece } => piece,
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(matches!(pieces[0], Drawn::Calendar { days, .. }
        if days.len() >= 182 && days[days.len() - 2..] == [1.0, 1.0]));
    assert!(matches!(pieces[1], Drawn::Line { points, .. }
        if points.len() == 4 && points[0].1 == 9.0));
    assert!(matches!(pieces[2], Drawn::Dial { share, value, detail }
        if *share == 0.625 && value == "5" && detail == "of 8"));
    assert!(matches!(pieces[3], Drawn::Countdown { date, .. } if date.contains("Jan 2, 2027")));
    assert!(pieces.iter().all(|piece| !piece.lines().is_empty()));
}

#[test]
fn records_are_found_in_json_and_csv() {
    let of = |text: &str, list: &str| data::records(&data::read(text), list);
    let wrapped = r#"{"totals": {"USD": 5}, "missing": [1], "items": [{"a": 1}, {"a": 2}]}"#;
    assert_eq!(of(wrapped, "").len(), 2);
    assert_eq!(of(wrapped, "totals")[0]["USD"], 5);
    let csv = "Category;Spent\r\n\"Food; drink\";\"1,200.50\"\n\nFun;3\n";
    let rows = of(csv, "");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["Category"], "Food; drink");
    assert_eq!(data::number(&rows[0]["Spent"]), Some(1200.5));
    assert_eq!(of("just words", "")[0]["text"], "just words");
    // A record's inner values are named by their path.
    let nested = of(
        r#"[{"images": [{"uri": "https://a.b/c.jpg"}], "by": {"name": "Q"}}]"#,
        "",
    );
    assert_eq!(data::fields(&nested), ["by.name", "images.uri"]);
    assert_eq!(data::at(&nested[0], "by.name"), Some(&json!("Q")));
}

#[test]
fn numbers_are_written_as_people_write_them() {
    for (n, money, text) in [
        (1234567.0, "", "1,234,567"),
        (0.012345, "", "0.0123"),
        (1234.5, "USD", "$1,234.50"),
        (-3.0, "GBP", "-£3"),
        (12.0, "SEK", "12 SEK"),
        (-0.0000001, "", "0"),
    ] {
        assert_eq!(draw::said(n, money), text);
    }
    assert_eq!(data::number_in("Blink 182"), None);
    assert_eq!(data::number_in("182 songs"), None);
    assert_eq!(data::number_in("€ 12"), Some(12.0));
}

#[test]
fn an_item_is_changed_by_words() {
    let fields: Vec<String> = ["title", "artist", "thumb", "worth", "year"]
        .map(String::from)
        .to_vec();
    let item = sample(
        &records(),
        vec![Piece {
            picture: "thumb".into(),
            title: "title".into(),
            detail: "artist,year".into(),
            value: "worth".into(),
            ..Piece::new(Kind::Pictures)
        }],
    );
    let to = |text: &str| shape::shape(&item, text, &fields, true).map(|(item, _)| item);
    assert_eq!(to("Bigger covers").unwrap().pieces[0].size, Size::Large);
    assert_eq!(
        to("make the pictures a bit smaller").unwrap().pieces[0].size,
        Size::Small
    );
    assert_eq!(to("sort by value").unwrap().sort, "-worth");
    assert_eq!(to("sort by artist").unwrap().sort, "artist");
    assert_eq!(to("sort by year, oldest first").unwrap().sort, "year");
    assert_eq!(to("show only five").unwrap().show, 5);
    assert_eq!(to("as a table").unwrap().pieces[0].kind, Kind::Table);
    assert_eq!(to("update every 2 hours").unwrap().minutes, 120);
    assert_eq!(to("Call it My Wall").unwrap().name, "My Wall");
    assert_eq!(to("hide the year").unwrap().pieces[0].detail, "artist");
    let bare = to("without the value").unwrap();
    assert_eq!(bare.pieces[0].value, draw::NOTHING);
    for other in [
        "sort by mood",
        "bigger text",
        "what is this",
        "show the weather",
    ] {
        assert_eq!(to(other), None, "{other}");
    }
    // Said in the chat, "call it a day" is no change of a name.
    for elsewhere in ["call it a day", "hide the year", "show 5"] {
        assert!(shape::shape(&item, elsewhere, &fields, false).is_none());
    }
}

#[test]
fn a_brains_answer_is_read_with_leeway_and_checked() {
    let text = "Sure! Here it is:\n```json\n{\"name\": \"Newest records\", \"source\": {\"from\": \
        \"skill\", \"skill\": \"discogs-toolkit\", \"command\": \"python3 scripts/discogs.py \
        search --sort added --limit 5 --json\"}, \"show\": \"5\", \"pieces\": [{\"kind\": \"wall\", \
        \"picture\": \"thumb\", \"detail\": [\"artist\", \"year\"], \"color\": \"red\"}]}\n```";
    let Ok(Answer::Item(item)) = maker::read(text) else {
        panic!("{:?}", maker::read(text));
    };
    assert_eq!((item.show, item.pieces[0].kind), (5, Kind::Pictures));
    assert_eq!(item.pieces[0].detail, "artist,year");
    assert_eq!(
        maker::read(r#"{"read": "x"}"#),
        Ok(Answer::Read("x".into()))
    );
    assert!(matches!(
        maker::read(r#"{"none": "No stocks."}"#),
        Ok(Answer::None(_))
    ));
    for bad in [
        "no json",
        r#"{"name": "a", "source": {"from": "sample", "rows": [{}]}}"#,
        r#"{"name": "a", "source": {"from": "web", "url": "http://a.b"}}"#,
        r#"{"name": "a", "source": {"from": "skill", "skill": "x", "command": "a | b"}}"#,
        r#"{"name": "a", "source": {"from": "rates", "quotes": ["EUR"]}, "pieces": [{"kind": "game"}]}"#,
    ] {
        assert!(maker::read(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_new_item_is_asked_for_in_so_many_words() {
    for yes in [
        "make me a card with my five newest records and what they're worth",
        "Can you build a widget that shows my runs?",
        "I want a watchlist for BTC and ETH",
    ] {
        assert!(maker::asked(yes, false).is_some(), "{yes}");
    }
    assert!(maker::asked("wall of my record covers", true).is_some());
    assert!(maker::asked("currency converter", true).is_some());
    for no in [
        "make a plan for the budget",
        "wall of my record covers",
        "make sure the card is paid",
        "give me tips for a budget",
        "what is a card",
    ] {
        assert!(maker::asked(no, false).is_none(), "{no}");
    }
}

#[test]
fn common_wishes_need_no_brain() {
    let of = |wish: &str| maker::quick(wish).map(|item| item.source);
    let coins = |all: &[(&str, &str)]| Source::Prices {
        coins: all
            .iter()
            .map(|(code, amount)| Coin {
                code: (*code).into(),
                amount: (*amount).into(),
            })
            .collect(),
        currency: "USD".into(),
    };
    assert_eq!(
        of("make me a bitcoin price chart"),
        Some(coins(&[("BTC", "")]))
    );
    assert_eq!(
        of("a watchlist for BTC, ETH and solana"),
        Some(coins(&[("BTC", ""), ("ETH", ""), ("SOL", "")]))
    );
    assert_eq!(
        of("make me a card for my holdings: 0.5 btc and 4 eth"),
        Some(coins(&[("BTC", "0.5"), ("ETH", "4")]))
    );
    assert!(matches!(of("a currency converter from euro to yen"),
        Some(Source::Rates { base, quotes }) if base == "EUR" && quotes == ["JPY"]));
    let item = maker::quick("make a budget card from ~/Documents/budget.csv").unwrap();
    assert_eq!((&*item.name, item.pieces[0].kind), ("Budget", Kind::Budget));
    for brain in [
        "a card with my newest records",
        "bitcoin news",
        "a card with AAPL",
    ] {
        assert_eq!(of(brain), None, "{brain}");
    }
    for item in ready_made() {
        item.check().unwrap();
        assert_eq!(Item::read(&item.to_text()), Ok(item));
    }
}

#[test]
fn a_shared_item_leaves_what_is_private_behind() {
    let home = std::env::temp_dir().join("someone");
    let mine = holdings(
        vec![Coin {
            code: "BTC".into(),
            amount: "0.5".into(),
        }],
        "USD",
    );
    assert!(!mine.source.may_be_asked_about());
    assert!(!mine.to_share(None).contains("0.5"));
    let path = home.join("money").join("budget.csv");
    let file = Item::new(
        "Budget",
        Source::File {
            path: path.to_str().unwrap().into(),
        },
        Vec::new(),
    );
    let shared = file.to_share(Some(&home));
    assert!(shared.contains("~/money/budget.csv"), "{shared}");
    assert!(!shared.contains("someone"));
    // One made for a later version, or no item at all, is not taken.
    assert!(Item::read(r#"{"item": 2}"#).unwrap_err().contains("newer"));
    assert!(Item::read(r#"{"a": 1}"#).is_err());
    assert!(Item::read(&shared.replace("\"name\"", "\"run\"")).is_err());
}

#[test]
fn items_are_kept_and_sources_agreed_to() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut item = ready_made().remove(0);
    keep(home, &item, None).unwrap();
    let old = item.clone();
    item.name = "Travel money".into();
    keep(home, &item, Some(&old)).unwrap();
    assert_eq!(kept(home), [item.clone()]);
    assert_eq!(redact_in(home, false, |text| text.contains("Travel")), 1);
    assert!(remove(home, "travel money").unwrap());
    assert!(kept(home).is_empty());

    let web = |url: &str| Source::Web { url: url.into() };
    let mut allowed = Allowed::load(home);
    assert!(!allowed.has(&item.source));
    allowed.add(home, &item.source).unwrap();
    allowed.add(home, &web("https://a.b/c")).unwrap();
    let allowed = Allowed::load(home);
    assert!(allowed.has(&item.source) && allowed.has(&web("https://a.b/c")));
    // An address with something else in it is another question.
    assert!(!allowed.has(&web("https://a.b/c?q=words")));
}

#[test]
fn sorting_the_five_newest_keeps_the_five_newest() {
    let rows =
        [(1, 9), (4, 2), (3, 5), (2, 7)].map(|(day, worth)| json!({"day": day, "worth": worth}));
    let mut item = Item::new(
        "A",
        Source::Sample {
            rows: rows.to_vec(),
        },
        Vec::new(),
    );
    item.sort = "-day".to_string();
    item.show = 3;
    let fields = ["day".to_string(), "worth".to_string()];
    let (next, _) = shape::shape(&item, "sort by worth", &fields, false).unwrap();
    assert_eq!((&*next.sort, &*next.order), ("-day", "-worth"));
    let shown = draw::draw(&next, &json!(rows), Local::now());
    let text = serde_json::to_string(&shown).unwrap();
    assert!(!text.contains('9'), "{text}");
    // All of them again, in the order they stand in.
    let (all, _) = shape::shape(&next, "show all", &fields, false).unwrap();
    assert_eq!((&*all.sort, &*all.order, all.show), ("-worth", "", 0));
}

#[test]
fn a_wall_of_pictures_shows_the_price() {
    let rows =
        |price: Value| json!([{"name": "Lamp", "price": price, "photo": "C:\\Shop\\lamp 1.PNG"}]);
    let badge = |piece: Value, price: Value| {
        let item = json!({"item": 1, "name": "Shop", "pieces": [piece],
            "source": {"from": "file", "path": "/a/shop.csv"}});
        let item: Item = serde_json::from_value(item).unwrap();
        match &draw(&item, &rows(price), noon())[0].1 {
            Slot::Piece {
                piece: Drawn::Pictures { items, .. },
            } => {
                assert_eq!(items[0].picture, "C:\\Shop\\lamp 1.PNG");
                items[0].badge.clone()
            }
            other => panic!("{other:?}"),
        }
    };
    let wall = json!({"kind": "pictures"});
    assert_eq!(badge(wall.clone(), json!("$24")), "$24");
    assert_eq!(badge(wall, json!("24")), "24");
    // Also where whoever designed it named only the picture and the title.
    let named = json!({"kind": "pictures", "picture": "photo", "title": "name"});
    assert_eq!(badge(named, json!("$24")), "$24");
    let without = json!({"kind": "pictures", "value": draw::NOTHING});
    assert_eq!(badge(without, json!("$24")), "");
}
