//! `projects/booking`, evening bookings for one restaurant, as its windows see it on any stack: what its page holds,
//! the checks that say a server of it does what the program's own tests say, and the load of an evening.
//!
//! A check is a test of `booking.sky` played through windows, so it reads nothing but what a page is sent: the seats a
//! slot shows, what the guest's booking says, what a call was answered. Three more say what the tests of Skelpy get
//! from `skelpy test --simulate` and a port has to be asked: guests at once take no more seats than a slot has, two
//! requests of one guest at once hold one booking, and what one window does the others see.

use crate::host::Host;
use crate::measure::Draws;
use crate::play::{
    A_WHILE, Asked, People, Phase, SOON, Tally, answered, done, first_by_name, made, measure, refused, report, text,
    whole,
};
use crate::window::{Answer, Arg, Screen, Target, Window};
use skelpy_core::value::json::Json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The cents of an amount, as a port says it, a number, or as Skelpy does, its digits and its currency.
pub fn cents(amount: Option<&Json>) -> Option<i64> {
    match amount? {
        Json::Int(cents) => Some(*cents),
        amount => match amount.get("amount")? {
            Json::Text(digits) => digits.replace('.', "").parse().ok(),
            _ => None,
        },
    }
}

/// The seats a page shows a slot has left; none of a slot it does not show.
pub fn seats(screen: &Screen, slot: &str) -> Option<i64> {
    let row = screen.rows("open_slots").iter().find(|row| text(row, "id").as_deref() == Some(slot))?;
    whole(row, "seats_left")
}

/// What a page says of its guest's booking: its state, its party, and the name it was made in.
pub fn mine(screen: &Screen) -> Option<(String, i64, Option<String>)> {
    let row = screen.rows("mine").first()?;
    Some((text(row, "state")?, whole(row, "party")?, text(row, "name")))
}

/// The arguments of a request.
pub fn request(slot: &str, party: i64, name: &str, phone: &str) -> [(&'static str, Arg); 4] {
    [
        ("slot", Arg::Id(slot.to_string())),
        ("party", Arg::Int(party)),
        ("name", Arg::Text(name.to_string())),
        ("phone", Arg::Text(phone.to_string())),
    ]
}

/// A page waited for until its guest's booking is in one of these states, and which.
///
/// # Errors
/// A booking that is in none of them within a while.
pub async fn state(window: &mut Window, states: &[&str]) -> Result<String, String> {
    let is = |screen: &Screen| mine(screen).is_some_and(|(state, ..)| states.contains(&state.as_str()));
    if window.until(SOON, is).await? {
        return Ok(mine(&window.screen).map(|(state, ..)| state).unwrap_or_default());
    }
    Err(format!("the booking is {:?}, not one of {states:?}", mine(&window.screen)))
}

// A page waited for until it shows a slot with so many seats left.
async fn shows(window: &mut Window, slot: &str, left: i64) -> Result<(), String> {
    if window.until(SOON, |screen| seats(screen, slot) == Some(left)).await? {
        return Ok(());
    }
    Err(format!("the slot shows {:?} seats left, not {left}", seats(&window.screen, slot)))
}

/// A server of the program, its operator, and the devices that come to it.
pub struct Evening {
    target: Target,
    host: Host,
    people: Arc<People>,
}

impl Evening {
    /// A server, with its operator reached.
    ///
    /// # Errors
    /// A server whose operator does not answer.
    pub async fn open(target: &Target) -> Result<Evening, String> {
        let people = Arc::new(People::new());
        let host = Host::open(target, &people.next()).await?;
        Ok(Evening { target: target.clone(), host, people })
    }

    /// A window of a new guest.
    ///
    /// # Errors
    /// A server that does not open one.
    pub async fn guest(&self) -> Result<Window, String> {
        Window::open(&self.target, &self.people.next(), false).await
    }

    /// A slot opened by the host with a label, and its `Id`.
    ///
    /// # Errors
    /// A server that did not open it.
    pub async fn slot(&mut self, label: &str, seats: i64) -> Result<String, String> {
        made(self.host.call("open_slot", &[("label", Arg::Text(label.into())), ("seats", Arg::Int(seats))]).await?)
    }

    // A slot whose label comes before that of every slot opened before it, on this run or another, so it is one of the
    // twelve a page shows.
    async fn shown(&mut self, seats: i64) -> Result<String, String> {
        self.slot(&first_by_name(), seats).await
    }
}

async fn a_guest_books(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let slot = evening.shown(4).await?;
    done(anna.call("request", &request(&slot, 2, "Anna", "555 0101")).await?)?;
    state(&mut anna, &["Confirmed"]).await?;
    shows(&mut anna, &slot, 2).await
}

async fn a_full_slot_declines(evening: &mut Evening) -> Result<(), String> {
    let (mut anna, mut luigi) = (evening.guest().await?, evening.guest().await?);
    let slot = evening.shown(3).await?;
    done(anna.call("request", &request(&slot, 2, "Anna", "555 0101")).await?)?;
    state(&mut anna, &["Confirmed"]).await?;
    done(luigi.call("request", &request(&slot, 2, "Luigi", "555 0102")).await?)?;
    state(&mut luigi, &["Declined"]).await?;
    shows(&mut luigi, &slot, 1).await
}

async fn a_slot_gives_the_seats_it_has(evening: &mut Evening) -> Result<(), String> {
    for (seats, first, then) in [(1, 1, 1), (5, 8, 5), (10, 3, 7), (10, 3, 8), (19, 8, 8), (4, 4, 1), (2, 3, 2)] {
        let said = |why: String| format!("{seats} seats, a party of {first} and then one of {then}: {why}");
        let (mut anna, mut luigi) = (evening.guest().await?, evening.guest().await?);
        let slot = evening.shown(seats).await?;
        done(anna.call("request", &request(&slot, first, "Anna", "555 0101")).await?)?;
        let left = if first <= seats { seats - first } else { seats };
        let wanted = if first <= seats { "Confirmed" } else { "Declined" };
        state(&mut anna, &[wanted]).await.map_err(said)?;
        shows(&mut anna, &slot, left).await.map_err(said)?;
        done(luigi.call("request", &request(&slot, then, "Luigi", "555 0102")).await?)?;
        let (wanted, left) = if then <= left { ("Confirmed", left - then) } else { ("Declined", left) };
        state(&mut luigi, &[wanted]).await.map_err(said)?;
        shows(&mut luigi, &slot, left).await.map_err(said)?;
    }
    Ok(())
}

async fn a_party_is_one_to_eight(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let slot = evening.shown(20).await?;
    let nine = anna.call("request", &request(&slot, 9, "Anna", "555 0101")).await?;
    refused(&nine, "a table seats one to eight")?;
    let zero = anna.call("request", &request(&slot, 0, "Anna", "555 0101")).await?;
    refused(&zero, "a table seats one to eight")?;
    done(anna.call("request", &request(&slot, 2, "Anna", "555 0101")).await?)?;
    let again = anna.call("request", &request(&slot, 2, "Anna", "555 0101")).await?;
    refused(&again, "you already have a booking")?;
    state(&mut anna, &["Confirmed"]).await?;
    shows(&mut anna, &slot, 18).await
}

async fn a_cancelled_booking_gives_the_seats_back(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let nothing = anna.call("cancel", &[]).await?;
    refused(&nothing, "nothing to cancel")?;
    let slot = evening.shown(4).await?;
    done(anna.call("request", &request(&slot, 3, "Anna", "555 0101")).await?)?;
    state(&mut anna, &["Confirmed"]).await?;
    done(anna.call("cancel", &[]).await?)?;
    state(&mut anna, &["Cancelled"]).await?;
    shows(&mut anna, &slot, 4).await?;
    let nothing = anna.call("cancel", &[]).await?;
    refused(&nothing, "nothing to cancel")?;
    done(anna.call("request", &request(&slot, 1, "Anna", "555 0101")).await?)?;
    state(&mut anna, &["Confirmed"]).await?;
    shows(&mut anna, &slot, 3).await
}

async fn only_the_host_opens_slots(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let slots = anna.screen.rows("open_slots").len();
    let opened = anna.call("open_slot", &[("label", Arg::Text("19:00".into())), ("seats", Arg::Int(4))]).await?;
    answered(&opened, &Answer::Failure("forbidden".into()))?;
    anna.watch(A_WHILE).await?;
    let now = evening.guest().await?.screen.rows("open_slots").len();
    if now == slots { Ok(()) } else { Err(format!("the page showed {slots} slots, and shows {now}")) }
}

async fn forgetting_a_guest_removes_the_name(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let slot = evening.shown(4).await?;
    done(anna.call("request", &request(&slot, 2, "Anna", "555 0101")).await?)?;
    state(&mut anna, &["Confirmed"]).await?;
    if mine(&anna.screen).and_then(|(.., name)| name).as_deref() != Some("Anna") {
        return Err(format!("the booking says {:?}, not the name it was made in", mine(&anna.screen)));
    }
    done(anna.call("forget_me", &[]).await?)?;
    let named = |screen: &Screen| mine(screen).is_none_or(|(.., name)| name.is_none());
    if !anna.until(SOON, named).await? {
        return Err(format!("the page still says {:?}", mine(&anna.screen)));
    }
    anna.watch(A_WHILE).await?;
    shows(&mut anna, &slot, 2).await
}

async fn the_quoted_deposit_moves_when_published(evening: &mut Evening) -> Result<(), String> {
    let mut anna = evening.guest().await?;
    let quoted = cents(anna.screen.get("quoted")).ok_or("the page shows no deposit")?;
    done(evening.host.call("set_deposit", &[("amount", Arg::Int(quoted + 1000))]).await?)?;
    anna.watch(A_WHILE).await?;
    if cents(anna.screen.get("quoted")) != Some(quoted) {
        return Err(format!("the page shows {:?} before the deposit is published", anna.screen.get("quoted")));
    }
    done(evening.host.call("publish_deposit", &[]).await?)?;
    if anna.until(SOON, |screen| cents(screen.get("quoted")) == Some(quoted + 1000)).await? {
        return Ok(());
    }
    Err(format!("the page shows {:?} after the deposit is published", anna.screen.get("quoted")))
}

async fn guests_at_once_take_no_more_seats_than_a_slot_has(evening: &mut Evening) -> Result<(), String> {
    let slot = evening.shown(10).await?;
    let mut asking = Vec::new();
    for n in 0..24_i64 {
        let (mut guest, slot, party) = (evening.guest().await?, slot.clone(), 1 + n % 3);
        asking.push(tokio::spawn(async move {
            done(guest.call("request", &request(&slot, party, "A guest", "555 0100")).await?)?;
            let state = state(&mut guest, &["Confirmed", "Declined"]).await?;
            Ok::<i64, String>(if state == "Confirmed" { party } else { 0 })
        }));
    }
    let mut taken = 0;
    for guest in asking {
        taken += guest.await.map_err(|err| err.to_string())??;
    }
    if !(8..=10).contains(&taken) {
        return Err(format!("the guests were confirmed {taken} seats of 10"));
    }
    shows(&mut evening.guest().await?, &slot, 10 - taken).await
}

async fn two_requests_of_one_guest_at_once_hold_one_booking(evening: &mut Evening) -> Result<(), String> {
    for _ in 0..8 {
        let slot = evening.shown(10).await?;
        let device = evening.people.next();
        let mut one = Window::open(&evening.target, &device, false).await?;
        let mut other = Window::open(&evening.target, &device, false).await?;
        let (asked, also) = (request(&slot, 2, "Anna", "555 0101"), request(&slot, 2, "Anna", "555 0101"));
        let (first, second) = tokio::join!(one.call("request", &asked), other.call("request", &also));
        let mut answers = [first?, second?];
        answers.sort_by_key(|answer| !matches!(answer, Answer::Ok(_)));
        done(answers[0].clone())?;
        answered(&answers[1], &Answer::Reject("you already have a booking".into()))?;
        state(&mut one, &["Confirmed"]).await?;
        state(&mut other, &["Confirmed"]).await?;
        shows(&mut one, &slot, 8).await?;
        one.watch(A_WHILE / 4).await?;
        shows(&mut one, &slot, 8).await?;
    }
    Ok(())
}

async fn what_one_window_does_the_others_see(evening: &mut Evening) -> Result<(), String> {
    let device = evening.people.next();
    let mut anna = Window::open(&evening.target, &device, false).await?;
    let mut her_phone = Window::open(&evening.target, &device, false).await?;
    let mut luigi = evening.guest().await?;
    let slot = evening.shown(6).await?;
    shows(&mut luigi, &slot, 6).await?;
    done(anna.call("request", &request(&slot, 4, "Anna", "555 0101")).await?)?;
    state(&mut her_phone, &["Confirmed"]).await?;
    shows(&mut luigi, &slot, 2).await?;
    shows(&mut her_phone, &slot, 2).await?;
    done(her_phone.call("cancel", &[]).await?)?;
    state(&mut anna, &["Cancelled"]).await?;
    shows(&mut luigi, &slot, 6).await?;
    match mine(&luigi.screen) {
        None => Ok(()),
        Some(seen) => Err(format!("another guest's page shows a booking, {seen:?}")),
    }
}

/// Each check of a server of the program, by its name, and what it found wrong.
///
/// # Errors
/// A server whose operator does not answer.
pub async fn checks(target: &Target) -> Result<Vec<(&'static str, Result<(), String>)>, String> {
    let mut evening = Evening::open(target).await?;
    let evening = &mut evening;
    Ok(vec![
        ("a guest books and the seats are taken", a_guest_books(evening).await),
        ("a full slot declines and leaves the seats alone", a_full_slot_declines(evening).await),
        ("a slot gives the seats it has to whoever they are enough for", a_slot_gives_the_seats_it_has(evening).await),
        ("a party is one to eight, and a guest holds one booking", a_party_is_one_to_eight(evening).await),
        (
            "a cancelled booking gives the seats back and frees the guest",
            a_cancelled_booking_gives_the_seats_back(evening).await,
        ),
        ("only the host opens slots", only_the_host_opens_slots(evening).await),
        (
            "forgetting a guest removes the name and keeps the seats taken",
            forgetting_a_guest_removes_the_name(evening).await,
        ),
        ("the quoted deposit moves when the host publishes it", the_quoted_deposit_moves_when_published(evening).await),
        (
            "guests at once take no more seats than a slot has",
            guests_at_once_take_no_more_seats_than_a_slot_has(evening).await,
        ),
        (
            "two requests of one guest at once hold one booking",
            two_requests_of_one_guest_at_once_hold_one_booking(evening).await,
        ),
        ("what one window does the others see", what_one_window_does_the_others_see(evening).await),
    ])
}

/// The seats of a slot that has them for everyone who comes, and of one that fills.
const MANY: i64 = 1_000_000_000;
const FEW: i64 = 40;

// What the guests of an evening did while it was measured, and the seats they hold of each slot since it began.
#[derive(Default)]
struct Guests {
    tally: Tally,
    confirmed: u64,
    declined: u64,
    held: HashMap<String, i64>,
}

// What the tasks of an evening share: the server, its devices, how often a guest cancels and asks to be forgotten,
// and where the evening is.
struct Shared {
    target: Target,
    people: Arc<People>,
    cancels: u64,
    forgets: u64,
    phase: Phase,
}

// One guest's visit: the page opened, a slot asked for that the page says has the seats, and of some guests the
// booking cancelled, and the guest forgotten.
async fn visit(shared: &Shared, draws: &mut Draws, guests: &mut Guests) -> Result<(), String> {
    let start = Instant::now();
    let mut window = Window::open(&shared.target, &shared.people.next(), false).await?;
    let opened = start.elapsed();
    let party = 1 + i64::try_from(draws.under(8)).unwrap_or(0);
    let slots: Vec<String> = window.screen.rows("open_slots").iter().filter_map(|row| text(row, "id")).collect();
    let with_seats: Vec<&String> =
        slots.iter().filter(|slot| seats(&window.screen, slot).is_some_and(|left| left >= party)).collect();
    let among = if with_seats.is_empty() { slots.iter().collect() } else { with_seats };
    let Some(slot) = among.get(usize::try_from(draws.under(among.len().max(1) as u64)).unwrap_or(0)) else {
        return Err("the page shows no slot".into());
    };
    let slot = (*slot).clone();
    let n = draws.under(10_000);
    let start = Instant::now();
    done(window.call("request", &request(&slot, party, &format!("Guest {n}"), &format!("555 {n:04}"))).await?)?;
    let confirmed = state(&mut window, &["Confirmed", "Declined"]).await? == "Confirmed";
    let booked = start.elapsed();
    if confirmed {
        *guests.held.entry(slot.clone()).or_default() += party;
    }
    let cancelled = if confirmed && shared.cancels > 0 && draws.under(shared.cancels) == 0 {
        let start = Instant::now();
        done(window.call("cancel", &[]).await?)?;
        state(&mut window, &["Cancelled"]).await?;
        *guests.held.entry(slot).or_default() -= party;
        Some(start.elapsed())
    } else {
        None
    };
    let forgotten = if shared.forgets > 0 && draws.under(shared.forgets) == 0 {
        let start = Instant::now();
        done(window.call("forget_me", &[]).await?)?;
        if !window.until(SOON, |screen| mine(screen).is_none_or(|(.., name)| name.is_none())).await? {
            return Err("a guest forgotten still has a name on the page".into());
        }
        Some(start.elapsed())
    } else {
        None
    };
    window.close().await;
    if shared.phase.measured() {
        guests.tally.visits += 1;
        guests.tally.step("opens", opened);
        guests.tally.step("books", booked);
        guests.confirmed += u64::from(confirmed);
        guests.declined += u64::from(!confirmed);
        if let Some(took) = cancelled {
            guests.tally.step("cancels", took);
        }
        if let Some(took) = forgotten {
            guests.tally.step("forgets", took);
        }
    }
    Ok(())
}

// A guest's place at the page all evening: one visit after another.
async fn guest(shared: Arc<Shared>, seed: u64) -> Guests {
    let (mut draws, mut guests) = (Draws::of(seed), Guests::default());
    while !shared.phase.over() {
        if let Err(why) = visit(&shared, &mut draws, &mut guests).await {
            guests.tally.failed += 1;
            guests.tally.wrong.get_or_insert(why);
            // A server that refuses every visit is not asked as fast as it refuses.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    guests
}

// A page that stays open all evening and reads what it is sent; once the evening is over, whether it shows the seats
// every slot ends with.
async fn watcher(
    shared: Arc<Shared>,
    ends: tokio::sync::watch::Receiver<Option<Vec<(String, i64)>>>,
) -> Option<String> {
    let mut window = match Window::open(&shared.target, &shared.people.next(), false).await {
        Ok(window) => window,
        Err(why) => return Some(why),
    };
    while ends.borrow().is_none() {
        if let Err(why) = window.watch(Duration::from_millis(250)).await {
            return Some(why);
        }
    }
    let ends = ends.borrow().clone().unwrap_or_default();
    let agrees = |screen: &Screen| ends.iter().all(|(slot, left)| seats(screen, slot) == Some(*left));
    let wrong = match window.until(SOON, agrees).await {
        Ok(true) => None,
        Ok(false) => Some("a page open all evening shows other seats than the evening ended with".to_string()),
        Err(why) => Some(why),
    };
    window.close().await;
    wrong
}

/// An evening played against a server, and what it measured: the visits done in a second, how long each step of a
/// visit took, what the processes of the stack cost, and whether the server kept what the program promises, the seats
/// of each slot as the guests were told and every page open all evening showing them. One booking in `some` is
/// cancelled.
///
/// # Errors
/// A server that does not open its slots, or its pages.
pub async fn load(target: &Target, asked: &Asked) -> Result<Json, String> {
    let mut evening = Evening::open(target).await?;
    let mut slots = Vec::new();
    for n in 0..12_i64 {
        let seats = if n % 6 == 5 { FEW } else { MANY };
        slots.push((evening.slot(&format!("{:02}:{:02}", 18 + n / 4, 15 * (n % 4)), seats).await?, seats));
    }
    let shared = Arc::new(Shared {
        target: target.clone(),
        people: Arc::clone(&evening.people),
        cancels: asked.some,
        forgets: asked.forgets,
        phase: Phase::default(),
    });
    let (ended, ends) = tokio::sync::watch::channel(None);
    let watchers: Vec<_> =
        (0..asked.watchers).map(|_| tokio::spawn(watcher(Arc::clone(&shared), ends.clone()))).collect();
    let guests: Vec<_> = (0..asked.visitors)
        .map(|n| tokio::spawn(guest(Arc::clone(&shared), asked.seed.wrapping_mul(1_000_003).wrapping_add(n as u64))))
        .collect();
    let measured = measure(asked, &shared.phase).await;
    let mut all = Guests::default();
    for guest in guests {
        let guest = guest.await.map_err(|err| err.to_string())?;
        all.tally.take(guest.tally);
        all.confirmed += guest.confirmed;
        all.declined += guest.declined;
        for (slot, held) in guest.held {
            *all.held.entry(slot).or_default() += held;
        }
    }
    // The seats each slot ends with, by what the guests were told: a page opened now shows them, and so does each
    // page that was open all evening.
    let ends: Vec<(String, i64)> =
        slots.iter().map(|(slot, seats)| (slot.clone(), seats - all.held.get(slot).copied().unwrap_or(0))).collect();
    let mut last = evening.guest().await?;
    let mut kept =
        last.until(SOON, |screen| ends.iter().all(|(slot, left)| seats(screen, slot) == Some(*left))).await?;
    if !kept {
        let shown: Vec<_> = ends.iter().map(|(slot, left)| (seats(&last.screen, slot), *left)).collect();
        let why = format!("the seats shown and those the guests were told are not the same: {shown:?}");
        all.tally.wrong.get_or_insert(why);
    }
    last.close().await;
    let _ = ended.send(Some(ends));
    for watcher in watchers {
        if let Some(why) = watcher.await.map_err(|err| err.to_string())? {
            kept = false;
            all.tally.wrong.get_or_insert(why);
        }
    }
    let more = vec![("confirmed", all.confirmed), ("declined", all.declined)];
    Ok(report("booking", target, asked, &measured, all.tally, more, kept))
}
