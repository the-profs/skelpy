//! `projects/courses`, the evening courses of a school, as its windows see it on any stack: what its page holds, the
//! checks that say a server of it does what the program's own tests say, and the load of a term.
//!
//! A check is a test of `courses.test.sky`, or a step of `browser.ts`, played through windows, so it reads nothing
//! but what a page is sent, what a call was answered, and what the office is told the registry holds. Four more say
//! what the tests of Skelpy get from `skelpy test --simulate` and a port has to be asked: students at once take no
//! more seats than a course has, two enrolments of one student at once hold one place, students who withdraw at once
//! pass each seat to one who waits, and what one window does the others see.
//!
//! A page shows the seats of the first fifty courses that were given seats, so the checks and the load are for a
//! server that is new.

use crate::host::Host;
use crate::measure::Draws;
use crate::play::{
    A_WHILE, Asked, People, Phase, SOON, Tally, answered, done, first_by_name, made, measure, refused, report, text,
    whole,
};
use crate::window::{Answer, Arg, Device, Screen, Stack, Target, Window};
use skelpy_core::value::json::Json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

// The rows a page holds of a flow, which a page of Skelpy names with the module that has it.
fn rows<'s>(screen: &'s Screen, flow: &str) -> &'s [Json] {
    let named = screen.names().find(|name| name.rsplit('.').next() == Some(flow));
    named.map_or(&[], |name| screen.rows(name))
}

/// The number a page says is its person's.
///
/// # Errors
/// A page that says none.
pub fn number(window: &Window) -> Result<String, String> {
    match window.screen.get("caller") {
        Some(Json::Text(number)) => Ok(number.clone()),
        other => Err(format!("the page says its person is {other:?}")),
    }
}

/// The seats a page shows a course has left; none of a course it does not show.
pub fn seats(screen: &Screen, course: &str) -> Option<i64> {
    let row = rows(screen, "seats_left").iter().find(|row| text(row, "id").as_deref() == Some(course))?;
    whole(row, "left")
}

/// What a page says of a place: its `Id`, its state, and the name and the mark it shows.
#[derive(Debug)]
pub struct Place {
    id: String,
    state: String,
    name: Option<String>,
    mark: Option<i64>,
}

fn place_of(row: &Json) -> Option<Place> {
    Some(Place { id: text(row, "id")?, state: text(row, "state")?, name: text(row, "name"), mark: whole(row, "mark") })
}

/// The place a page says its student holds in a course: the last they asked for.
pub fn mine(screen: &Screen, course: &str) -> Option<Place> {
    rows(screen, "mine").iter().rfind(|row| text(row, "course").as_deref() == Some(course)).and_then(place_of)
}

// The places a page shows of its person's class, in their order.
fn class(screen: &Screen) -> Vec<Place> {
    rows(screen, "my_class").iter().filter_map(place_of).collect()
}

/// A page waited for until its student's place in a course is in one of these states, and the place.
///
/// # Errors
/// A place that is in none of them within a while.
pub async fn state(window: &mut Window, course: &str, states: &[&str]) -> Result<Place, String> {
    let is = |screen: &Screen| mine(screen, course).is_some_and(|place| states.contains(&place.state.as_str()));
    if window.until(SOON, is).await? {
        return mine(&window.screen, course).ok_or_else(|| "the place went".to_string());
    }
    Err(format!("the place is {:?}, not one of {states:?}", mine(&window.screen, course)))
}

// A page waited for until it shows a course with so many seats left.
async fn shows(window: &mut Window, course: &str, left: i64) -> Result<(), String> {
    if window.until(SOON, |screen| seats(screen, course) == Some(left)).await? {
        return Ok(());
    }
    Err(format!("the course shows {:?} seats left, not {left}", seats(&window.screen, course)))
}

/// A server of the program, its office, and the devices that come to it.
pub struct School {
    target: Target,
    office: Host,
    people: Arc<People>,
}

impl School {
    /// A server, with its office reached.
    ///
    /// # Errors
    /// A server whose operator does not answer.
    pub async fn open(target: &Target) -> Result<School, String> {
        let people = Arc::new(People::new());
        let office = Host::open(target, &people.next()).await?;
        Ok(School { target: target.clone(), office, people })
    }

    /// A window of a new person.
    ///
    /// # Errors
    /// A server that does not open one.
    pub async fn person(&self) -> Result<Window, String> {
        Window::open(&self.target, &self.people.next(), false).await
    }

    /// A course the office opens for a teacher, by their number, with so many seats, and its `Id`. Its title comes
    /// before that of every course opened before it, so it is one of those a page shows.
    ///
    /// # Errors
    /// A server that did not open it.
    pub async fn course(&mut self, teacher: &str, seats: i64) -> Result<String, String> {
        let (title, teacher) = (Arg::Text(first_by_name()), Arg::Id(teacher.to_string()));
        let opens = effect(&self.target, "catalog", "open_course");
        let course = made(self.office.call(&opens, &[("title", title), ("teacher", teacher)]).await?)?;
        if seats > 0 {
            let adds = effect(&self.target, "seats", "add_seats");
            done(self.office.call(&adds, &[("course", Arg::Id(course.clone())), ("n", Arg::Int(seats))]).await?)?;
        }
        Ok(course)
    }

    // The numbers of the students the registry holds for a course, as the office is told them: a list of
    // registrations, each with its course and its student by these names, as JSON or as Skelpy prints a record.
    async fn registered(&mut self, course: &str) -> Result<Vec<String>, String> {
        let asks = effect(&self.target, "enrolments", "registrations");
        let Answer::Ok(told) = self.office.call(&asks, &[("course", Arg::Id(course.to_string()))]).await? else {
            return Err("the office is not told what the registry holds".into());
        };
        let told = told.unwrap_or_default().replace('-', "");
        let words: Vec<&str> =
            told.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
        let (courses, students) = (after(&words, "course"), after(&words, "student"));
        if courses.iter().any(|held| *held != course.replace('-', "")) || courses.len() != students.len() {
            return Err(format!("the office is told the registry holds {told}"));
        }
        Ok(students.into_iter().map(str::to_string).collect())
    }

    // The registry waited for until it holds these students for a course and no other: it is written a moment after
    // the place is.
    async fn registers(&mut self, course: &str, students: &[&str]) -> Result<(), String> {
        let mut wanted: Vec<String> = students.iter().map(|student| student.replace('-', "")).collect();
        wanted.sort();
        let end = Instant::now() + SOON;
        loop {
            let mut held = self.registered(course).await?;
            held.sort();
            if held == wanted {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("the registry holds {held:?} for the course, not {wanted:?}"));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

// The words that come after a name, each time it is said.
fn after<'w>(words: &[&'w str], name: &str) -> Vec<&'w str> {
    words.windows(2).filter(|pair| pair[0] == name).map(|pair| pair[1]).collect()
}

// The name a stack calls an effect by: Skelpy with the module that has it, a port by the effect alone.
fn effect(target: &Target, module: &str, name: &str) -> String {
    if target.stack == Stack::Skelpy { format!("{module}.{name}") } else { name.to_string() }
}

// A student asks for a place in a course, in a name.
async fn enrol(window: &mut Window, target: &Target, course: &str, name: &str) -> Result<Answer, String> {
    let args = [("course", Arg::Id(course.to_string())), ("name", Arg::Text(name.to_string()))];
    window.call(&effect(target, "catalog", "enrol"), &args).await
}

async fn withdraw(window: &mut Window, target: &Target, place: &str) -> Result<Answer, String> {
    window.call(&effect(target, "enrolments", "withdraw"), &[("id", Arg::Id(place.to_string()))]).await
}

async fn mark(window: &mut Window, target: &Target, place: &str, grade: i64) -> Result<Answer, String> {
    let args = [("id", Arg::Id(place.to_string())), ("grade", Arg::Int(grade))];
    window.call(&effect(target, "enrolments", "mark"), &args).await
}

// A student who enrols and is in one of these states, and their place.
async fn enrolled(
    window: &mut Window,
    target: &Target,
    course: &str,
    name: &str,
    states: &[&str],
) -> Result<Place, String> {
    done(enrol(window, target, course, name).await?)?;
    state(window, course, states).await
}

async fn a_student_takes_a_seat_and_the_next_waits(school: &mut School) -> Result<(), String> {
    let (mut anna, mut bruno, carla) = (school.person().await?, school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 1).await?;
    let target = school.target.clone();
    enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    enrolled(&mut bruno, &target, &course, "Bruno", &["Waiting"]).await?;
    shows(&mut bruno, &course, 0).await?;
    school.registers(&course, &[&number(&anna)?]).await
}

async fn a_student_holds_one_place_in_a_course(school: &mut School) -> Result<(), String> {
    let (mut anna, carla) = (school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 3).await?;
    let target = school.target.clone();
    enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    done(enrol(&mut anna, &target, &course, "Anna").await?)?;
    anna.watch(A_WHILE).await?;
    let places = rows(&anna.screen, "mine").len();
    if places != 1 {
        return Err(format!("the student's page shows {places} places"));
    }
    shows(&mut anna, &course, 2).await?;
    refused(&enrol(&mut anna, &target, &course, "").await?, "write your name")?;
    refused(&enrol(&mut anna, &target, &"0".repeat(32), "Anna").await?, "no such course")
}

async fn a_student_who_withdraws_passes_the_seat(school: &mut School) -> Result<(), String> {
    let (mut anna, mut bruno, mut dario) = (school.person().await?, school.person().await?, school.person().await?);
    let carla = school.person().await?;
    let course = school.course(&number(&carla)?, 1).await?;
    let target = school.target.clone();
    let held = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    enrolled(&mut bruno, &target, &course, "Bruno", &["Waiting"]).await?;
    enrolled(&mut dario, &target, &course, "Dario", &["Waiting"]).await?;
    done(withdraw(&mut anna, &target, &held.id).await?)?;
    state(&mut anna, &course, &["Withdrawn"]).await?;
    state(&mut bruno, &course, &["Admitted"]).await?;
    dario.watch(A_WHILE).await?;
    state(&mut dario, &course, &["Waiting"]).await?;
    shows(&mut dario, &course, 0).await?;
    school.registers(&course, &[&number(&bruno)?]).await
}

async fn the_last_to_withdraw_gives_the_seat_back(school: &mut School) -> Result<(), String> {
    let (mut anna, carla) = (school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 1).await?;
    let target = school.target.clone();
    let held = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    shows(&mut anna, &course, 0).await?;
    done(withdraw(&mut anna, &target, &held.id).await?)?;
    shows(&mut anna, &course, 1).await?;
    refused(&withdraw(&mut anna, &target, &held.id).await?, "already withdrawn")?;
    school.registers(&course, &[]).await
}

async fn only_the_teacher_marks(school: &mut School) -> Result<(), String> {
    let (mut anna, mut bruno) = (school.person().await?, school.person().await?);
    let (mut carla, mut elena) = (school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 1).await?;
    let target = school.target.clone();
    let first = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    let second = enrolled(&mut bruno, &target, &course, "Bruno", &["Waiting"]).await?;
    let forbidden = Answer::Failure("forbidden".into());
    answered(&mark(&mut elena, &target, &first.id, 8).await?, &forbidden)?;
    answered(&mark(&mut anna, &target, &first.id, 10).await?, &forbidden)?;
    answered(&withdraw(&mut elena, &target, &first.id).await?, &forbidden)?;
    refused(&mark(&mut carla, &target, &first.id, 11).await?, "a mark is from 1 to 10")?;
    refused(&mark(&mut carla, &target, &second.id, 7).await?, "only a student admitted is marked")?;
    done(mark(&mut carla, &target, &first.id, 8).await?)?;
    if !anna.until(SOON, |screen| mine(screen, &course).is_some_and(|place| place.mark == Some(8))).await? {
        return Err(format!("the student's page says {:?}, not the mark", mine(&anna.screen, &course)));
    }
    match mine(&bruno.screen, &course).and_then(|place| place.mark) {
        None => Ok(()),
        Some(mark) => Err(format!("a student who waits is shown the mark {mark}")),
    }
}

async fn only_the_office_opens_courses(school: &mut School) -> Result<(), String> {
    let mut anna = school.person().await?;
    let (courses, target) = (rows(&anna.screen, "all_courses").len(), school.target.clone());
    let forbidden = Answer::Failure("forbidden".into());
    let args = [("title", Arg::Text("Spanish A1".into())), ("teacher", Arg::Id(number(&anna)?))];
    answered(&anna.call(&effect(&target, "catalog", "open_course"), &args).await?, &forbidden)?;
    let args = [("course", Arg::Id(number(&anna)?)), ("n", Arg::Int(5))];
    answered(&anna.call(&effect(&target, "seats", "add_seats"), &args).await?, &forbidden)?;
    let args = [("course", Arg::Id(number(&anna)?))];
    answered(&anna.call(&effect(&target, "enrolments", "registrations"), &args).await?, &forbidden)?;
    anna.watch(A_WHILE).await?;
    let now = rows(&school.person().await?.screen, "all_courses").len();
    if now == courses { Ok(()) } else { Err(format!("the page showed {courses} courses, and shows {now}")) }
}

async fn the_office_says_a_title_and_seats(school: &mut School) -> Result<(), String> {
    let carla = school.person().await?;
    let (teacher, target) = (Arg::Id(number(&carla)?), school.target.clone());
    let opens = effect(&target, "catalog", "open_course");
    let untitled = school.office.call(&opens, &[("title", Arg::Text(String::new())), ("teacher", teacher)]).await?;
    refused(&untitled, "a course needs a title")?;
    let course = school.course(&number(&carla)?, 2).await?;
    let adds = effect(&target, "seats", "add_seats");
    let none = school.office.call(&adds, &[("course", Arg::Id(course.clone())), ("n", Arg::Int(0))]).await?;
    refused(&none, "add at least one seat")?;
    done(school.office.call(&adds, &[("course", Arg::Id(course.clone())), ("n", Arg::Int(3))]).await?)?;
    let mut anna = school.person().await?;
    shows(&mut anna, &course, 5).await?;
    // The page says the seats with the course's title, which it has a moment after the course is opened.
    let titled = |screen: &Screen| {
        let title = |flow: &str| {
            rows(screen, flow).iter().find(|row| text(row, "id").as_deref() == Some(&course))?.get("title").cloned()
        };
        matches!((title("seats_left"), title("all_courses")), (Some(Json::Text(left)), Some(Json::Text(all))) if left == all)
    };
    if anna.until(SOON, titled).await? {
        Ok(())
    } else {
        Err("the seats of the course are shown without its title".into())
    }
}

async fn a_student_forgotten_keeps_the_place(school: &mut School) -> Result<(), String> {
    let (mut anna, mut carla) = (school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 1).await?;
    let target = school.target.clone();
    let held = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    done(mark(&mut carla, &target, &held.id, 9).await?)?;
    let marked = |screen: &Screen| mine(screen, &course).is_some_and(|place| place.mark == Some(9));
    if !anna.until(SOON, marked).await?
        || mine(&anna.screen, &course).and_then(|place| place.name).as_deref() != Some("Anna")
    {
        return Err(format!("the student's page says {:?}, not the name and the mark", mine(&anna.screen, &course)));
    }
    done(anna.call("forget_me", &[]).await?)?;
    let cleared = |place: &Place| place.name.is_none() && place.mark.is_none() && place.state == "Admitted";
    if !anna.until(SOON, |screen| mine(screen, &course).is_some_and(|place| cleared(&place))).await? {
        return Err(format!("the page of a student forgotten says {:?}", mine(&anna.screen, &course)));
    }
    if !carla.until(SOON, |screen| class(screen).first().is_some_and(cleared)).await? {
        return Err(format!("the teacher's page says {:?} of a student forgotten", class(&carla.screen)));
    }
    anna.watch(A_WHILE).await?;
    shows(&mut anna, &course, 0).await?;
    school.registers(&course, &[&number(&anna)?]).await
}

async fn the_teacher_sees_the_class(school: &mut School) -> Result<(), String> {
    let (mut anna, mut bruno, target) = (school.person().await?, school.person().await?, school.target.clone());
    let device = school.people.next();
    let mut carla = Window::open(&target, &device, false).await?;
    let course = school.course(&number(&carla)?, 1).await?;
    let first = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
    enrolled(&mut bruno, &target, &course, "Bruno", &["Waiting"]).await?;
    done(mark(&mut carla, &target, &first.id, 7).await?)?;
    // The class in the order its students asked, each by name, and the mark of the one who has it.
    let said = |screen: &Screen| -> Vec<(Option<String>, String, Option<i64>)> {
        class(screen).into_iter().map(|place| (place.name, place.state, place.mark)).collect()
    };
    let wanted = vec![
        (Some("Anna".to_string()), "Admitted".to_string(), Some(7)),
        (Some("Bruno".to_string()), "Waiting".to_string(), None),
    ];
    if !carla.until(SOON, |screen| said(screen) == wanted).await? {
        return Err(format!("the teacher's page says the class is {:?}", said(&carla.screen)));
    }
    // A page the teacher opens now says what the one that was told as it happened says.
    let again = Window::open(&target, &device, false).await?;
    if said(&again.screen) != wanted {
        return Err(format!("a page the teacher opens says the class is {:?}", said(&again.screen)));
    }
    bruno.watch(A_WHILE).await?;
    for (student, page) in [("Anna", &anna), ("Bruno", &bruno)] {
        let (class, places) = (class(&page.screen).len(), rows(&page.screen, "mine").len());
        if class != 0 || places != 1 {
            return Err(format!("the page of {student} shows {class} places of a class and {places} of its own"));
        }
    }
    Ok(())
}

async fn students_at_once_take_no_more_seats_than_a_course_has(school: &mut School) -> Result<(), String> {
    let carla = school.person().await?;
    let course = school.course(&number(&carla)?, 5).await?;
    let mut asking = Vec::new();
    for n in 0..16 {
        let (mut student, target, course) = (school.person().await?, school.target.clone(), course.clone());
        asking.push(tokio::spawn(async move {
            let place =
                enrolled(&mut student, &target, &course, &format!("Student {n}"), &["Admitted", "Waiting"]).await?;
            Ok::<_, String>((number(&student)?, place.state == "Admitted"))
        }));
    }
    let mut admitted = Vec::new();
    for student in asking {
        let (number, seated) = student.await.map_err(|err| err.to_string())??;
        if seated {
            admitted.push(number);
        }
    }
    if admitted.len() != 5 {
        return Err(format!("{} students were admitted to a course of 5 seats", admitted.len()));
    }
    shows(&mut school.person().await?, &course, 0).await?;
    school.registers(&course, &admitted.iter().map(String::as_str).collect::<Vec<_>>()).await
}

async fn two_enrolments_of_one_student_at_once_hold_one_place(school: &mut School) -> Result<(), String> {
    let (carla, target) = (school.person().await?, school.target.clone());
    for _ in 0..8 {
        let course = school.course(&number(&carla)?, 10).await?;
        let device = school.people.next();
        let mut one = Window::open(&target, &device, false).await?;
        let mut other = Window::open(&target, &device, false).await?;
        let (first, second) =
            tokio::join!(enrol(&mut one, &target, &course, "Anna"), enrol(&mut other, &target, &course, "Anna"));
        done(first?)?;
        done(second?)?;
        state(&mut one, &course, &["Admitted"]).await?;
        state(&mut other, &course, &["Admitted"]).await?;
        shows(&mut one, &course, 9).await?;
        one.watch(A_WHILE / 4).await?;
        shows(&mut one, &course, 9).await?;
        let places = rows(&one.screen, "mine").len();
        if places != 1 {
            return Err(format!("the student's page shows {places} places"));
        }
        school.registers(&course, &[&number(&one)?]).await?;
    }
    Ok(())
}

async fn students_who_withdraw_at_once_pass_each_seat(school: &mut School) -> Result<(), String> {
    let (carla, target) = (school.person().await?, school.target.clone());
    for _ in 0..4 {
        let course = school.course(&number(&carla)?, 2).await?;
        let (mut anna, mut bruno) = (school.person().await?, school.person().await?);
        let held = enrolled(&mut anna, &target, &course, "Anna", &["Admitted"]).await?;
        let also = enrolled(&mut bruno, &target, &course, "Bruno", &["Admitted"]).await?;
        // Three wait, each in line before the next asks.
        let mut waiting = Vec::new();
        for name in ["Dario", "Elena", "Furio"] {
            let mut student = school.person().await?;
            enrolled(&mut student, &target, &course, name, &["Waiting"]).await?;
            waiting.push(student);
        }
        let (first, second) =
            tokio::join!(withdraw(&mut anna, &target, &held.id), withdraw(&mut bruno, &target, &also.id));
        done(first?)?;
        done(second?)?;
        let [dario, elena, furio] = &mut waiting[..] else { return Err("three wait".into()) };
        state(dario, &course, &["Admitted"]).await?;
        state(elena, &course, &["Admitted"]).await?;
        furio.watch(A_WHILE / 4).await?;
        state(furio, &course, &["Waiting"]).await?;
        shows(furio, &course, 0).await?;
        school.registers(&course, &[&number(dario)?, &number(elena)?]).await?;
    }
    Ok(())
}

async fn what_one_window_does_the_others_see(school: &mut School) -> Result<(), String> {
    let (target, device) = (school.target.clone(), school.people.next());
    let mut anna = Window::open(&target, &device, false).await?;
    let mut her_phone = Window::open(&target, &device, false).await?;
    let (mut luigi, mut carla) = (school.person().await?, school.person().await?);
    let course = school.course(&number(&carla)?, 2).await?;
    shows(&mut luigi, &course, 2).await?;
    done(enrol(&mut anna, &target, &course, "Anna").await?)?;
    let held = state(&mut her_phone, &course, &["Admitted"]).await?;
    shows(&mut luigi, &course, 1).await?;
    let class_is =
        |state: &'static str| move |screen: &Screen| class(screen).first().is_some_and(|place| place.state == state);
    if !carla.until(SOON, class_is("Admitted")).await? {
        return Err(format!("the teacher's page says the class is {:?}", class(&carla.screen)));
    }
    done(withdraw(&mut her_phone, &target, &held.id).await?)?;
    state(&mut anna, &course, &["Withdrawn"]).await?;
    shows(&mut luigi, &course, 2).await?;
    if !carla.until(SOON, class_is("Withdrawn")).await? {
        return Err(format!("the teacher's page says the class is {:?}", class(&carla.screen)));
    }
    let (places, of_class) = (rows(&luigi.screen, "mine").len(), class(&luigi.screen).len());
    if places + of_class == 0 {
        Ok(())
    } else {
        Err(format!("another student's page shows {places} places and {of_class} of a class"))
    }
}

/// Each check of a server of the program, by its name, and what it found wrong.
///
/// # Errors
/// A server whose operator does not answer.
pub async fn checks(target: &Target) -> Result<Vec<(&'static str, Result<(), String>)>, String> {
    let mut school = School::open(target).await?;
    let school = &mut school;
    Ok(vec![
        (
            "a student enrols and takes a seat; the next one waits",
            a_student_takes_a_seat_and_the_next_waits(school).await,
        ),
        ("a student holds one place in a course", a_student_holds_one_place_in_a_course(school).await),
        (
            "a student who withdraws passes the seat to the first who waits",
            a_student_who_withdraws_passes_the_seat(school).await,
        ),
        (
            "the last to withdraw gives the seat back to the course",
            the_last_to_withdraw_gives_the_seat_back(school).await,
        ),
        ("only the teacher of the course marks, and only a student admitted", only_the_teacher_marks(school).await),
        ("only the office opens courses and adds seats", only_the_office_opens_courses(school).await),
        ("the office says a title and how many seats", the_office_says_a_title_and_seats(school).await),
        (
            "a student forgotten keeps the place, and loses the name and the mark",
            a_student_forgotten_keeps_the_place(school).await,
        ),
        ("the teacher sees the class by name, and no student another's", the_teacher_sees_the_class(school).await),
        (
            "students at once take no more seats than a course has",
            students_at_once_take_no_more_seats_than_a_course_has(school).await,
        ),
        (
            "two enrolments of one student at once hold one place",
            two_enrolments_of_one_student_at_once_hold_one_place(school).await,
        ),
        (
            "students who withdraw at once pass each seat to one who waits",
            students_who_withdraw_at_once_pass_each_seat(school).await,
        ),
        ("what one window does the others see", what_one_window_does_the_others_see(school).await),
    ])
}

/// The seats of a course that has them for every student who comes, and of one that fills.
const MANY: i64 = 1_000_000_000;
const FEW: i64 = 40;
/// How many courses a term has, each with its teacher, and how many windows one teacher has open at once at most: a
/// server of Skelpy lets a person have sixteen.
const COURSES: u64 = 12;
const DESKS: usize = 8;
/// How long the registry is waited for, once a term is over, to hold who the pages say is admitted.
const SETTLES: Duration = Duration::from_mins(1);

// A course of a term: its seats, and its teacher, who marks from a window opened for it.
struct Course {
    id: String,
    seats: i64,
    teacher: Device,
    desks: Semaphore,
}

// What the students of a term did while it was measured, and the seats they hold, since it began, of each course
// that has seats for all.
#[derive(Default)]
struct Students {
    tally: Tally,
    admitted: u64,
    waiting: u64,
    held: HashMap<String, i64>,
}

// What the tasks of a term share: the server, its devices, its courses, how often a student withdraws, is marked,
// and asks to be forgotten, and where the term is.
struct Shared {
    target: Target,
    people: Arc<People>,
    courses: Vec<Course>,
    some: u64,
    forgets: u64,
    phase: Phase,
}

// One student's visit: the page opened and a place asked for in a course, which the page then says is theirs or
// waited for. Of some students the teacher then marks the one admitted, from a window of their own, and the
// student's page says the mark; of as many the place is withdrawn; and some ask to be forgotten.
async fn visit(shared: &Shared, draws: &mut Draws, students: &mut Students) -> Result<(), String> {
    let start = Instant::now();
    let mut window = Window::open(&shared.target, &shared.people.next(), false).await?;
    let opened = start.elapsed();
    let course = &shared.courses[usize::try_from(draws.under(COURSES)).unwrap_or(0)];
    let name = format!("Student {}", draws.under(10_000));
    let start = Instant::now();
    let place = enrolled(&mut window, &shared.target, &course.id, &name, &["Admitted", "Waiting"]).await?;
    let enrolled = start.elapsed();
    let admitted = place.state == "Admitted";
    if course.seats == MANY {
        if !admitted {
            return Err("a student waits for a course that has seats for all".into());
        }
        *students.held.entry(course.id.clone()).or_default() += 1;
    }
    let does = if shared.some > 0 { draws.under(shared.some) } else { u64::MAX };
    let marked = if admitted && does == 1 {
        let grade = 1 + i64::try_from(draws.under(10)).unwrap_or(0);
        let desk = course.desks.acquire().await.map_err(|err| err.to_string())?;
        let start = Instant::now();
        let mut teacher = Window::open(&shared.target, &course.teacher, false).await?;
        done(mark(&mut teacher, &shared.target, &place.id, grade).await?)?;
        teacher.close().await;
        drop(desk);
        if !window.until(SOON, |screen| mine(screen, &course.id).is_some_and(|place| place.mark == Some(grade))).await?
        {
            return Err("a student marked is not shown the mark".into());
        }
        Some(start.elapsed())
    } else {
        None
    };
    let withdrawn = if does == 0 {
        let start = Instant::now();
        done(withdraw(&mut window, &shared.target, &place.id).await?)?;
        state(&mut window, &course.id, &["Withdrawn"]).await?;
        if course.seats == MANY {
            *students.held.entry(course.id.clone()).or_default() -= 1;
        }
        Some(start.elapsed())
    } else {
        None
    };
    let forgotten = if shared.forgets > 0 && draws.under(shared.forgets) == 0 {
        let start = Instant::now();
        done(window.call("forget_me", &[]).await?)?;
        if !window.until(SOON, |screen| mine(screen, &course.id).is_none_or(|place| place.name.is_none())).await? {
            return Err("a student forgotten still has a name on the page".into());
        }
        Some(start.elapsed())
    } else {
        None
    };
    window.close().await;
    if shared.phase.measured() {
        students.tally.visits += 1;
        students.tally.step("opens", opened);
        students.tally.step("enrols", enrolled);
        students.admitted += u64::from(admitted);
        students.waiting += u64::from(!admitted);
        for (name, took) in [("is marked", marked), ("withdraws", withdrawn), ("is forgotten", forgotten)] {
            if let Some(took) = took {
                students.tally.step(name, took);
            }
        }
    }
    Ok(())
}

// A student's place at the page all term: one visit after another, each of a new student.
async fn student(shared: Arc<Shared>, seed: u64) -> Students {
    let (mut draws, mut students) = (Draws::of(seed), Students::default());
    while !shared.phase.over() {
        if let Err(why) = visit(&shared, &mut draws, &mut students).await {
            students.tally.failed += 1;
            students.tally.wrong.get_or_insert(why);
            // A server that refuses every visit is not asked as fast as it refuses.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    students
}

// A page that stays open all term and reads what it is sent; once the term is over, whether it shows the seats every
// course ends with.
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
    let agrees = |screen: &Screen| ends.iter().all(|(course, left)| seats(screen, course) == Some(*left));
    let wrong = match window.until(SOON, agrees).await {
        Ok(true) => None,
        Ok(false) => Some("a page open all term shows other seats than the term ended with".to_string()),
        Err(why) => Some(why),
    };
    window.close().await;
    wrong
}

// How many rows the registry holds, by the command a load was given for it: none when it was given none.
async fn registry_holds(command: Option<&str>) -> Result<Option<i64>, String> {
    let Some(command) = command else { return Ok(None) };
    let ran = tokio::process::Command::new("sh").arg("-c").arg(command).output().await;
    let ran = ran.map_err(|err| format!("{command}: {err}"))?;
    let (said, wrong) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    said.trim().parse().map(Some).map_err(|_| format!("{command} said {} {}", said.trim(), wrong.trim()))
}

// The seats each course ends with, once the registry holds as many students of each course that fills as the seats
// the page says are taken, and as many in all as the seats taken of every course, when the load was given how to
// count them: a course with seats for all by what its students were told, and one that fills by what the page says,
// and how long the registry took. None when the page and the registry do not come to agree. The page is looked at
// first, which asks the server nothing, and the registry once the page shows what the students were told.
async fn ends(
    school: &mut School,
    shared: &Shared,
    held: &HashMap<String, i64>,
    registry: Option<&str>,
) -> Result<Option<(Vec<(String, i64)>, Duration)>, String> {
    let (start, mut last) = (Instant::now(), school.person().await?);
    loop {
        let told = |course: &&Course| course.seats == MANY;
        let shows = |course: &Course| seats(&last.screen, &course.id);
        let page = shared
            .courses
            .iter()
            .filter(told)
            .all(|course| shows(course) == Some(MANY - held.get(&course.id).copied().unwrap_or(0)));
        let mut ends: Vec<(String, i64)> = Vec::new();
        for course in shared.courses.iter().filter(|_| page) {
            let Some(left) = shows(course) else { break };
            if course.seats != MANY {
                let registered = i64::try_from(school.registered(&course.id).await?.len()).unwrap_or(i64::MAX);
                if left < 0 || left + registered != course.seats {
                    break;
                }
            }
            ends.push((course.id.clone(), left));
        }
        if ends.len() == shared.courses.len() {
            let taken: i64 = shared.courses.iter().zip(&ends).map(|(course, (_, left))| course.seats - left).sum();
            if registry_holds(registry).await?.is_none_or(|rows| rows == taken) {
                last.close().await;
                return Ok(Some((ends, start.elapsed())));
            }
        }
        if start.elapsed() > SETTLES {
            last.close().await;
            return Ok(None);
        }
        last.watch(Duration::from_millis(20)).await?;
    }
}

/// A term played against a server, and what it measured: the visits done in a second, how long each step of a visit
/// took, what the processes of the stack cost, how long after the term the registry held who is admitted, and whether
/// the server kept what the program promises: the seats of each course as the students were told, as many students
/// in the registry as seats taken, and every page open all term showing the seats. One visit in `some` withdraws,
/// and of as many the teacher marks the student.
///
/// # Errors
/// A server that does not open its courses, or its pages.
pub async fn load(target: &Target, asked: &Asked) -> Result<Json, String> {
    let mut school = School::open(target).await?;
    let mut courses = Vec::new();
    for n in 0..COURSES {
        let (seats, teacher) = (if n % 6 == 5 { FEW } else { MANY }, school.people.next());
        let desk = Window::open(target, &teacher, false).await?;
        let id = school.course(&number(&desk)?, seats).await?;
        desk.close().await;
        courses.push(Course { id, seats, teacher, desks: Semaphore::new(DESKS) });
    }
    let shared = Arc::new(Shared {
        target: target.clone(),
        people: Arc::clone(&school.people),
        courses,
        some: asked.some,
        forgets: asked.forgets,
        phase: Phase::default(),
    });
    let (ended, told) = tokio::sync::watch::channel(None);
    let watchers: Vec<_> =
        (0..asked.watchers).map(|_| tokio::spawn(watcher(Arc::clone(&shared), told.clone()))).collect();
    let students: Vec<_> = (0..asked.visitors)
        .map(|n| tokio::spawn(student(Arc::clone(&shared), asked.seed.wrapping_mul(1_000_003).wrapping_add(n as u64))))
        .collect();
    let measured = measure(asked, &shared.phase).await;
    let mut all = Students::default();
    for student in students {
        let student = student.await.map_err(|err| err.to_string())?;
        all.tally.take(student.tally);
        all.admitted += student.admitted;
        all.waiting += student.waiting;
        for (course, held) in student.held {
            *all.held.entry(course).or_default() += held;
        }
    }
    let (mut kept, mut settled) = (true, 0);
    if let Some((ends, took)) = ends(&mut school, &shared, &all.held, asked.registry.as_deref()).await? {
        settled = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        let _ = ended.send(Some(ends));
    } else {
        kept = false;
        all.tally
            .wrong
            .get_or_insert("the seats shown, those the students were told, and the registry do not agree".into());
        let _ = ended.send(Some(Vec::new()));
    }
    for watcher in watchers {
        if let Some(why) = watcher.await.map_err(|err| err.to_string())? {
            kept = false;
            all.tally.wrong.get_or_insert(why);
        }
    }
    let more = vec![("admitted", all.admitted), ("waiting", all.waiting), ("registry_settles_ms", settled)];
    Ok(report("courses", target, asked, &measured, all.tally, more, kept))
}
