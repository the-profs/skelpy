//! `projects/teams`, the projects of companies, each company's kept apart from the others', as its windows see it on
//! any stack: what its pages hold, the checks that say a server of it does what the program's own tests say, and the
//! load of a working day.
//!
//! A check is a test of `teams.test.sky` or a step of `browser.ts` played through windows, so it reads nothing but what
//! a page is sent. Two more say what a port has to be asked: members who add one person at once make one member of
//! them, and people who make companies at once each work in their own.

use crate::measure::Draws;
use crate::play::{A_WHILE, Asked, People, Phase, SOON, Tally, done, first_by_name, measure, refused, report, text};
use crate::window::{Answer, Arg, Place, Screen, Target, Window};
use skelpy_core::value::json::Json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first page, of no company, and the page of a company.
const START: Place<'static> = Place { of: None, screen: "Start" };

fn within(company: &str) -> Place<'_> {
    Place { of: Some(company), screen: "Projects" }
}

/// The number a page says its person has, which a member adds them to a company by.
pub fn number(screen: &Screen) -> Option<String> {
    match screen.get("caller")? {
        Json::Text(number) => Some(number.clone()),
        _ => None,
    }
}

/// The companies a first page says its person is in, each with its name once the page has it.
pub fn companies(screen: &Screen) -> Vec<(String, Option<String>)> {
    let rows = screen.rows("mine").iter();
    rows.filter_map(|row| Some((text(row, "company")?, text(row, "company_name")))).collect()
}

/// The projects a company's page shows: of each its `Id`, its title, and whether it is done.
pub fn projects(screen: &Screen) -> Vec<(String, String, bool)> {
    let rows = screen.rows("all_projects").iter();
    rows.filter_map(|row| Some((text(row, "id")?, text(row, "title")?, row.get("done") == Some(&Json::Bool(true)))))
        .collect()
}

// The project of a title a page shows.
fn project(screen: &Screen, title: &str) -> Option<(String, bool)> {
    projects(screen).into_iter().find(|(_, held, _)| held == title).map(|(id, _, done)| (id, done))
}

// The name a company's page says the company has.
fn named(screen: &Screen) -> Option<String> {
    text(screen.rows("here").first()?, "name")
}

// How many members a company's page says the company has: a count, which a port names `members` and Skelpy by the
// place of the page that reads it, `mine#Projects.1`.
fn members(screen: &Screen) -> i64 {
    let count = screen.names().find(|name| *name == "members" || name.starts_with("mine#"));
    match count.and_then(|name| screen.get(name)) {
        Some(Json::Int(count)) => *count,
        _ => 0,
    }
}

// A page waited for until it shows what is looked for, and what it shows said when it does not.
async fn shows(window: &mut Window, what: &str, seen: impl Fn(&Screen) -> bool) -> Result<(), String> {
    if window.until(SOON, seen).await? {
        return Ok(());
    }
    let held: Vec<String> = window
        .screen
        .names()
        .map(|name| format!("{name}: {}", window.screen.get(name).unwrap_or(&Json::Null).line()))
        .collect();
    Err(format!("the page does not show {what}: {}", held.join(", ")))
}

/// A company made by the person of a window at the first page, which is then at the company's: its `Id`.
///
/// # Errors
/// A server that did not make it, or did not let its maker in.
pub async fn founds(window: &mut Window, name: &str) -> Result<String, String> {
    match window.call("open_company", &[("name", Arg::Text(name.into()))]).await? {
        // A port answers the company, and its page opens it.
        Answer::Ok(Some(company)) => {
            if window.go(within(&company)).await? {
                Ok(company)
            } else {
                Err("the maker of a company is not let into it".into())
            }
        }
        // Skelpy takes the window there itself.
        Answer::Ok(None) => {
            if window.until(SOON, |screen| screen.of.is_some()).await? {
                Ok(window.screen.of.clone().unwrap_or_default())
            } else {
                Err("the maker of a company is not taken into it".into())
            }
        }
        other => Err(format!("open_company was answered {other:?}")),
    }
}

/// A project added by a member at a company's page, and its `Id` once the page shows it.
///
/// # Errors
/// A server that did not add it, or a page that does not show it.
pub async fn adds(window: &mut Window, title: &str) -> Result<String, String> {
    done(window.call("add_project", &[("title", Arg::Text(title.into()))]).await?)?;
    shows(window, title, |screen| project(screen, title).is_some()).await?;
    Ok(project(&window.screen, title).map(|(id, _)| id).unwrap_or_default())
}

async fn add_member(window: &mut Window, number: &str) -> Result<Answer, String> {
    window.call("add_member", &[("number", Arg::Text(number.into()))]).await
}

async fn finish(window: &mut Window, project: &str) -> Result<Answer, String> {
    window.call("finish", &[("id", Arg::Id(project.into()))]).await
}

// The people of the checks: each a new device.
struct Office {
    target: Target,
    people: People,
}

impl Office {
    async fn person(&self) -> Result<Window, String> {
        Window::open(&self.target, &self.people.next(), false).await
    }
}

async fn a_new_person_is_in_no_company(office: &Office) -> Result<(), String> {
    let anna = office.person().await?;
    if number(&anna.screen).is_none() {
        return Err("the page says no number of its person".into());
    }
    match companies(&anna.screen).len() {
        0 => Ok(()),
        n => Err(format!("a new person is in {n} companies")),
    }
}

async fn making_a_company_makes_its_maker_a_member(office: &Office) -> Result<(), String> {
    let device = office.people.next();
    let mut anna = Window::open(&office.target, &device, false).await?;
    let mut her_phone = Window::open(&office.target, &device, false).await?;
    let acme = founds(&mut anna, "Acme").await?;
    shows(&mut anna, "the company's name", |screen| named(screen).as_deref() == Some("Acme")).await?;
    shows(&mut anna, "one member", |screen| members(screen) == 1).await?;
    let listed = |screen: &Screen| companies(screen) == [(acme.clone(), Some("Acme".to_string()))];
    shows(&mut her_phone, "the company by its name on the first page", listed).await?;
    // The address of the company opens it to her.
    let at_once = Window::open_in(&office.target, &device, within(&acme)).await?;
    if at_once.screen.of.as_deref() != Some(acme.as_str()) {
        return Err("a member at the address of the company is not let in".into());
    }
    if !her_phone.go(within(&acme)).await? || !her_phone.go(START).await? {
        return Err("a member does not go into the company and back".into());
    }
    shows(&mut her_phone, "the company on the first page it came back to", listed).await
}

async fn a_company_has_a_name(office: &Office) -> Result<(), String> {
    let mut anna = office.person().await?;
    let unnamed = anna.call("open_company", &[("name", Arg::Text(String::new()))]).await?;
    refused(&unnamed, "write the company's name")?;
    anna.watch(A_WHILE).await?;
    match (companies(&anna.screen).len(), &anna.screen.of) {
        (0, None) => Ok(()),
        found => Err(format!("a company with no name was made: {found:?}")),
    }
}

async fn a_member_adds_projects_and_finishes_them(office: &Office) -> Result<(), String> {
    let mut anna = office.person().await?;
    let acme = founds(&mut anna, "Acme").await?;
    let rockets = adds(&mut anna, "Rockets").await?;
    let untitled = anna.call("add_project", &[("title", Arg::Text(String::new()))]).await?;
    refused(&untitled, "write the project's title")?;
    // A company is no project.
    refused(&finish(&mut anna, &acme).await?, "no such project")?;
    done(finish(&mut anna, &rockets).await?)?;
    shows(&mut anna, "the project done", |screen| project(screen, "Rockets") == Some((rockets.clone(), true))).await?;
    match projects(&anna.screen).len() {
        1 => Ok(()),
        n => Err(format!("the company has {n} projects, not the one that was added")),
    }
}

async fn a_page_shows_the_first_hundred_projects(office: &Office) -> Result<(), String> {
    let device = office.people.next();
    let mut anna = Window::open(&office.target, &device, false).await?;
    let acme = founds(&mut anna, "Acme").await?;
    let mut her_phone = Window::open_in(&office.target, &device, within(&acme)).await?;
    let add = |title: String| [("title", Arg::Text(title))];
    // A hundred projects, not in the order of their titles.
    for n in (1..=100).map(|n| (n * 37) % 101) {
        done(anna.call("add_project", &add(format!("Project {n:03}"))).await?)?;
    }
    // The titles a page shows, in their order: which rows a page holds is what a window of the comparison keeps.
    let titles = |screen: &Screen| {
        let mut titles: Vec<String> = projects(screen).into_iter().map(|project| project.1).collect();
        titles.sort();
        titles
    };
    let all: Vec<String> = (1..=100).map(|n| format!("Project {n:03}")).collect();
    shows(&mut her_phone, "the hundred projects by their titles", |screen| titles(screen) == all).await?;
    let last = project(&her_phone.screen, "Project 100").map(|(id, _)| id).unwrap_or_default();
    // One that comes after them all is not shown, and one that comes before takes the place of the last.
    done(anna.call("add_project", &add("Project 101".into())).await?)?;
    done(anna.call("add_project", &add("Project 000".into())).await?)?;
    let first: Vec<String> = (0..100).map(|n| format!("Project {n:03}")).collect();
    shows(&mut her_phone, "the first hundred once one more came before them", |screen| titles(screen) == first).await?;
    // The one that is no longer shown is still the company's, and is finished without coming back to the page.
    done(finish(&mut anna, &last).await?)?;
    her_phone.watch(A_WHILE).await?;
    anna.watch(A_WHILE).await?;
    if titles(&her_phone.screen) != first || titles(&anna.screen) != first {
        return Err(format!("the page shows {:?}", titles(&her_phone.screen)));
    }
    let again = Window::open_in(&office.target, &device, within(&acme)).await?;
    if titles(&again.screen) == first {
        Ok(())
    } else {
        Err(format!("a page opened now shows {:?}", titles(&again.screen)))
    }
}

async fn a_member_adds_a_person_by_their_number(office: &Office) -> Result<(), String> {
    let (mut anna, mut bruno) = (office.person().await?, office.person().await?);
    let acme = founds(&mut anna, "Acme").await?;
    adds(&mut anna, "Rockets").await?;
    let his = number(&bruno.screen).ok_or("the page says no number of its person")?;
    refused(&add_member(&mut anna, "someone").await?, "a number is 32 letters and digits")?;
    done(add_member(&mut anna, &his).await?)?;
    shows(&mut anna, "two members", |screen| members(screen) == 2).await?;
    let listed = |screen: &Screen| companies(screen) == [(acme.clone(), Some("Acme".to_string()))];
    shows(&mut bruno, "the company he was added to, with no page opened again", listed).await?;
    refused(&add_member(&mut anna, &his).await?, "already a member")?;
    if !bruno.go(within(&acme)).await? {
        return Err("a person added to a company is not let into it".into());
    }
    shows(&mut bruno, "the company's project", |screen| project(screen, "Rockets").is_some()).await?;
    anna.watch(A_WHILE).await?;
    match members(&anna.screen) {
        2 => Ok(()),
        n => Err(format!("the company has {n} members, not two")),
    }
}

async fn a_person_in_two_companies_sees_each_in_its_own(office: &Office) -> Result<(), String> {
    let device = office.people.next();
    let mut anna = Window::open(&office.target, &device, false).await?;
    let mut her_phone = Window::open(&office.target, &device, false).await?;
    let mut bruno = office.person().await?;
    let hers = number(&anna.screen).ok_or("the page says no number of its person")?;
    founds(&mut anna, "Acme").await?;
    let rockets = adds(&mut anna, "Rockets").await?;
    let globex = founds(&mut bruno, "Globex").await?;
    let lasers = adds(&mut bruno, "Lasers").await?;
    done(add_member(&mut bruno, &hers).await?)?;
    shows(&mut her_phone, "both companies", |screen| companies(screen).len() == 2).await?;
    if !her_phone.go(within(&globex)).await? {
        return Err("a person added to a company is not let into it".into());
    }
    let only = |title: &'static str| move |screen: &Screen| projects(screen).iter().map(|p| p.1.as_str()).eq([title]);
    shows(&mut her_phone, "the projects of Globex and no other", only("Lasers")).await?;
    // A project of Acme is none in Globex, to a member of both.
    refused(&finish(&mut her_phone, &rockets).await?, "no such project")?;
    done(finish(&mut her_phone, &lasers).await?)?;
    shows(&mut bruno, "the project another member finished", |screen| project(screen, "Lasers").is_some_and(|p| p.1))
        .await?;
    anna.watch(A_WHILE).await?;
    if project(&anna.screen, "Rockets") != Some((rockets, false)) || projects(&anna.screen).len() != 1 {
        return Err(format!("Acme's page shows {:?} after what was done in Globex", projects(&anna.screen)));
    }
    Ok(())
}

async fn a_person_who_is_no_member_is_not_let_in(office: &Office) -> Result<(), String> {
    let mut anna = office.person().await?;
    let device = office.people.next();
    let acme = founds(&mut anna, "Acme").await?;
    let rockets = adds(&mut anna, "Rockets").await?;
    // At the address of the company he is at his own companies.
    let mut bruno = Window::open_in(&office.target, &device, within(&acme)).await?;
    if bruno.screen.of.is_some() || !companies(&bruno.screen).is_empty() {
        return Err("a person who is no member is at the company's page".into());
    }
    if bruno.go(within(&acme)).await? {
        return Err("a person who is no member goes into the company".into());
    }
    // And a call of the company's is not his to make.
    match finish(&mut bruno, &rockets).await? {
        Answer::Failure(_) => {}
        other => return Err(format!("a call of a company by a person outside it was answered {other:?}")),
    }
    bruno.watch(A_WHILE).await?;
    anna.watch(A_WHILE).await?;
    let held: Vec<String> =
        bruno.screen.names().map(|name| bruno.screen.get(name).map_or(String::new(), Json::line)).collect();
    if held.iter().any(|value| value.contains("Rockets") || value.contains("Acme")) {
        return Err(format!("the page of a person who is no member holds what is the company's: {held:?}"));
    }
    match project(&anna.screen, "Rockets") {
        Some((_, false)) => Ok(()),
        found => Err(format!("the project is {found:?} after a person outside the company asked to finish it")),
    }
}

async fn members_adding_one_person_at_once_make_one_member(office: &Office) -> Result<(), String> {
    for _ in 0..8 {
        let (mut anna, mut bruno, mut carla) = (office.person().await?, office.person().await?, office.person().await?);
        let acme = founds(&mut anna, "Acme").await?;
        let his = number(&bruno.screen).ok_or("the page says no number of its person")?;
        let hers = number(&carla.screen).ok_or("the page says no number of its person")?;
        done(add_member(&mut anna, &his).await?)?;
        if !bruno.until(SOON, |screen| !companies(screen).is_empty()).await? || !bruno.go(within(&acme)).await? {
            return Err("a person added to a company is not let into it".into());
        }
        let (first, second) = tokio::join!(add_member(&mut anna, &hers), add_member(&mut bruno, &hers));
        let mut answers = [first?, second?];
        answers.sort_by_key(|answer| !matches!(answer, Answer::Ok(_)));
        done(answers[0].clone())?;
        if !matches!(answers[1], Answer::Ok(_)) {
            refused(&answers[1], "already a member")?;
        }
        anna.until(SOON, |screen| members(screen) >= 3).await?;
        carla.until(SOON, |screen| !companies(screen).is_empty()).await?;
        anna.watch(A_WHILE / 2).await?;
        carla.watch(A_WHILE / 2).await?;
        if members(&anna.screen) != 3 || companies(&carla.screen).len() != 1 {
            let found = (members(&anna.screen), companies(&carla.screen).len());
            return Err(format!("they were answered {answers:?}, and the members and her companies are {found:?}"));
        }
    }
    Ok(())
}

async fn people_making_companies_at_once_each_work_in_their_own(office: &Office) -> Result<(), String> {
    let mut making = Vec::new();
    for n in 0..16 {
        let mut person = office.person().await?;
        making.push(tokio::spawn(async move {
            let (name, title) = (format!("Company {n}"), format!("Project {n}"));
            founds(&mut person, &name).await?;
            adds(&mut person, &title).await?;
            shows(&mut person, "its name", |screen| named(screen).as_deref() == Some(name.as_str())).await?;
            person.watch(A_WHILE).await?;
            let held = projects(&person.screen);
            if held.len() == 1 && held[0].1 == title && members(&person.screen) == 1 {
                Ok(())
            } else {
                Err(format!("{name} shows {held:?} and {} members", members(&person.screen)))
            }
        }));
    }
    for person in making {
        person.await.map_err(|err| err.to_string())??;
    }
    Ok(())
}

/// Each check of a server of the program, by its name, and what it found wrong.
///
/// # Errors
/// None: a check says what it found.
pub async fn checks(target: &Target) -> Result<Vec<(&'static str, Result<(), String>)>, String> {
    let office = &Office { target: target.clone(), people: People::new() };
    Ok(vec![
        ("a new person is in no company", a_new_person_is_in_no_company(office).await),
        (
            "making a company makes its maker its first member, who works in it at once",
            making_a_company_makes_its_maker_a_member(office).await,
        ),
        ("a company has a name", a_company_has_a_name(office).await),
        ("a member adds projects and finishes them", a_member_adds_projects_and_finishes_them(office).await),
        ("a page shows a company's first hundred projects", a_page_shows_the_first_hundred_projects(office).await),
        ("a member adds a person by their number", a_member_adds_a_person_by_their_number(office).await),
        (
            "a person in two companies sees each in its own",
            a_person_in_two_companies_sees_each_in_its_own(office).await,
        ),
        ("a person who is no member is not let in", a_person_who_is_no_member_is_not_let_in(office).await),
        (
            "members who add one person at once make one member of them",
            members_adding_one_person_at_once_make_one_member(office).await,
        ),
        (
            "people who make companies at once each work in their own",
            people_making_companies_at_once_each_work_in_their_own(office).await,
        ),
    ])
}

/// How many projects a company holds before the people of the load leave it alone: its page shows a hundred.
const FULL: usize = 60;

// A company of the load: who is in it, by their devices, and the projects it holds that are not done.
struct Company {
    id: String,
    members: Vec<crate::window::Device>,
    open: Vec<String>,
    projects: usize,
}

// What the tasks of a day share: the server, its devices, the companies made so far that a member may come back to,
// how often a visit makes a company, and where the day is.
struct Shared {
    target: Target,
    people: People,
    companies: Mutex<Vec<Company>>,
    founds: u64,
    phase: Phase,
}

// A visit that makes a company: a new person makes it and adds two projects, adds a colleague, a new person too, by
// their number, and the colleague, whose first page shows the company, goes into it and finishes a project.
async fn makes(shared: &Shared, n: u64, tally: &mut Tally) -> Result<(), String> {
    let (founder, colleague) = (shared.people.next(), shared.people.next());
    let start = Instant::now();
    let mut one = Window::open(&shared.target, &founder, false).await?;
    let opened = start.elapsed();
    let mut other = Window::open(&shared.target, &colleague, false).await?;
    let start = Instant::now();
    let company = founds(&mut one, &format!("Company {n}")).await?;
    let founding = start.elapsed();
    let start = Instant::now();
    let first = adds(&mut one, &format!("{} a", first_by_name())).await?;
    let added = start.elapsed();
    let second = adds(&mut one, &format!("{} b", first_by_name())).await?;
    let number = number(&other.screen).ok_or("the page says no number of its person")?;
    let start = Instant::now();
    done(add_member(&mut one, &number).await?)?;
    shows(&mut other, "the company its person was added to", |screen| !companies(screen).is_empty()).await?;
    let joined = start.elapsed();
    let start = Instant::now();
    if !other.go(within(&company)).await? {
        return Err("a person added to a company is not let into it".into());
    }
    let entered = start.elapsed();
    let start = Instant::now();
    done(finish(&mut other, &first).await?)?;
    shows(&mut one, "the project a colleague finished", |screen| projects(screen).iter().any(|p| p.0 == first && p.2))
        .await?;
    let finished = start.elapsed();
    one.close().await;
    other.close().await;
    let made = Company { id: company, members: vec![founder, colleague], open: vec![second], projects: 2 };
    shared.companies.lock().map_err(|_| "a visit failed while it held the companies")?.push(made);
    if shared.phase.measured() {
        tally.visits += 1;
        tally.step("opens", opened);
        tally.step("founds", founding);
        tally.step("adds", added);
        tally.step("joins", joined);
        tally.step("enters", entered);
        tally.step("finishes", finished);
    }
    Ok(())
}

// A visit of a member who comes back: the first page shows their companies, they go into one, add a project, and
// finish one that is not done.
async fn returns(shared: &Shared, draws: &mut Draws, tally: &mut Tally) -> Result<bool, String> {
    let taken = {
        let mut companies = shared.companies.lock().map_err(|_| "a visit failed while it held the companies")?;
        if companies.is_empty() {
            return Ok(false);
        }
        let at = usize::try_from(draws.under(companies.len() as u64)).unwrap_or(0);
        companies.swap_remove(at)
    };
    let mut company = taken;
    let member = company.members[usize::try_from(draws.under(company.members.len() as u64)).unwrap_or(0)].clone();
    let start = Instant::now();
    let mut window = Window::open(&shared.target, &member, false).await?;
    let opened = start.elapsed();
    if !companies(&window.screen).iter().any(|(id, _)| *id == company.id) {
        return Err("the first page of a member does not show their company".into());
    }
    let start = Instant::now();
    if !window.go(within(&company.id)).await? {
        return Err("a member is not let into their company".into());
    }
    let entered = start.elapsed();
    if projects(&window.screen).len() != company.projects {
        let found = (projects(&window.screen).len(), company.projects);
        return Err(format!("a company shows other projects than were added to it: {found:?}"));
    }
    let start = Instant::now();
    let added = adds(&mut window, &format!("{} c", first_by_name())).await?;
    let adding = start.elapsed();
    company.projects += 1;
    company.open.push(added);
    let project = company.open.swap_remove(usize::try_from(draws.under(company.open.len() as u64)).unwrap_or(0));
    let start = Instant::now();
    done(finish(&mut window, &project).await?)?;
    shows(&mut window, "the project finished", |screen| projects(screen).iter().any(|p| p.0 == project && p.2)).await?;
    let finished = start.elapsed();
    window.close().await;
    if company.projects < FULL {
        shared.companies.lock().map_err(|_| "a visit failed while it held the companies")?.push(company);
    }
    if shared.phase.measured() {
        tally.visits += 1;
        tally.step("opens", opened);
        tally.step("enters", entered);
        tally.step("adds", adding);
        tally.step("finishes", finished);
    }
    Ok(true)
}

// A person's place at the program all day: one visit after another, of which one in so many makes a company.
async fn visitor(shared: Arc<Shared>, seed: u64) -> Tally {
    let (mut draws, mut tally) = (Draws::of(seed), Tally::default());
    while !shared.phase.over() {
        let makes_one = shared.founds == 0 || draws.under(shared.founds) == 0;
        let visit = async {
            if !makes_one && returns(&shared, &mut draws, &mut tally).await? {
                return Ok(());
            }
            makes(&shared, draws.next(), &mut tally).await
        };
        let visited: Result<(), String> = visit.await;
        if let Err(why) = visited {
            tally.failed += 1;
            tally.wrong.get_or_insert(why);
            // A server that refuses every visit is not asked as fast as it refuses.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    tally
}

/// A working day played against a server, and what it measured: the visits done in a second, how long each step
/// took, what the processes of the stack cost, and whether the server kept what the program promises, each company
/// showing the projects that were added to it and no other. One visit in `some` makes a company, with a colleague;
/// the others are of a member who comes back to theirs.
///
/// # Errors
/// A server that does not open its pages.
pub async fn load(target: &Target, asked: &Asked) -> Result<Json, String> {
    let shared = Arc::new(Shared {
        target: target.clone(),
        people: People::new(),
        companies: Mutex::new(Vec::new()),
        founds: asked.some,
        phase: Phase::default(),
    });
    let visitors: Vec<_> = (0..asked.visitors)
        .map(|n| tokio::spawn(visitor(Arc::clone(&shared), asked.seed.wrapping_mul(1_000_003).wrapping_add(n as u64))))
        .collect();
    let measured = measure(asked, &shared.phase).await;
    let mut all = Tally::default();
    for visitor in visitors {
        all.take(visitor.await.map_err(|err| err.to_string())?);
    }
    // Each company a member comes back to shows the projects the visits added to it, done or not as they left them.
    let companies =
        std::mem::take(&mut *shared.companies.lock().map_err(|_| "a visit failed while it held the companies")?);
    let mut kept = true;
    for company in companies.iter().take(200) {
        let mut window = Window::open_in(target, &company.members[0], within(&company.id)).await?;
        let agrees = |screen: &Screen| {
            let held = projects(screen);
            let open = held.iter().filter(|project| !project.2).count();
            held.len() == company.projects && open == company.open.len()
        };
        if window.screen.of.as_deref() != Some(company.id.as_str()) || !window.until(SOON, agrees).await? {
            kept = false;
            let found = (projects(&window.screen).len(), company.projects, company.open.len());
            all.wrong.get_or_insert(format!("a company shows other projects than the visits left it: {found:?}"));
        }
        window.close().await;
    }
    let more = vec![("companies", companies.len() as u64)];
    Ok(report("teams", target, asked, &measured, all, more, kept))
}
