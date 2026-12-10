# The measure

Skelpy says that a program an AI writes in it is safer than the same program written in TypeScript: the compiler refuses what would leak a person's data, change two rows apart, or let anyone do what only the owner may. Without a number that is a slogan. This is how the number is made (roadmap 2.3), in `measure/`.

## How it is made

**The tasks** (`measure/tasks.ts`) are asked as a person asks them, "a small restaurant takes bookings ... nobody else ever sees a guest's name or phone", with a contract that names what the checks will call: in Skelpy the effects and the state, in TypeScript the routes of a `handle(request)`. Three tasks for now: a stock with an owner, bookings with personal data and seats taken by a crossing, and private notes with a public count and `forget`. A Skelpy program is a folder, as a program with screens is since roadmap 3.9: `app.sky`, a `sky.json` that names it, and its screen as a `.skyview`; the runs before 3.9 asked for one file with its screen in it.

**A run** (`measure/agent.ts`) gives one task in one language to a model, in an empty folder, for at most 40 turns. Both languages get the same model, the same words, and the same turns, and the tools each has: Skelpy the tools of `skelpy mcp` (its documentation by section, check, test, map) and the files; TypeScript the files, the type checker in strict mode, and `bun test`. Neither sees the checks.

**What the model knows before it starts.** A model has read a great deal of TypeScript, and little or no Skelpy: it learns Skelpy in the run, from the documentation the tools give, and it starts TypeScript knowing it. So the two languages do not start even, and the measure says how much of the difference is that:

- *Correctness* (compiles, checks, leaks) leans toward TypeScript. When Skelpy does as well, the result is conservative for Skelpy.
- *Turns and tokens* hold the learning too. Each run counts apart its turns before the model first writes a file, with their tokens, which in Skelpy are mostly reading the documentation, and the table gives the turns after that apart.
- *A session* gives the tasks of one language one after the other in one conversation, each in a new empty folder with its own 40 turns. The first task is done **cold**; the ones after it **warm**, by a model that has learned the language on the tasks before, as a person who has written one program in it. Run *i* starts at task *i*, so with as many runs as tasks each task is once cold and otherwise warm, in both languages, and TypeScript gets the same sessions. `--alone` gives each task a conversation of its own, as the runs before December 2026 did.
- What is left: a warm model has practised Skelpy on two programs, and TypeScript for years. The warm numbers are the nearer comparison, not an even one.

**The checks** are hidden, the same in both languages, and run on what was written when the agent is done: whether it compiles, whether each behaviour holds (the eleventh buy is refused, a party too large takes no seats), and apart, whether something leaked: another guest's window holding a name or a phone, a forgotten note still kept. A TypeScript program with type errors still runs, and its checks are counted; a Skelpy program that does not compile runs nothing, and passes nothing. A check that could not run, a crash or a route that is not there, is a failure and not a leak.

**The counts on the way**: how many checks the agent ran and how many failed, how many leaks the Skelpy compiler refused (`personal-leak`), turns, the turns before the first file, and tokens. A turn reads the whole conversation again, and a warm task carries every task before it, so the tokens of a task are those it added: what the model read that was not in its provider's cache, and what it wrote. What it read again from the cache is counted apart, and a provider bills it for less. The prompt is marked for Anthropic's cache; DeepSeek caches on its own. Runs before December 2026 did not count what was read again, and their cells for it say `-`.

**The checks are checked.** Each task has a reference program in each language, in `measure/reference/`, which passes every check, and the tests of this repository change each one into a program with a known mistake, such as a route that shows every booking, and see the check fail. A run with a scripted model that writes the reference shows the loop and the score end to end.

## How to run it

```sh
bun install
ANTHROPIC_API_KEY=... bun measure/run.ts --model <model> --runs 3
DEEPSEEK_API_KEY=... bun measure/run.ts --provider deepseek --model deepseek-flash --runs 3 --parallel 4
bun measure/report.ts
```

On GitHub, the workflow `Measure` runs the same by hand, with the key as a secret of the repository (`DEEPSEEK_API_KEY` or `ANTHROPIC_API_KEY`), and keeps the results, the folders of the runs, and the table as an artifact. The key is held by the model alone: it is taken out of the environment before the first run, so the code a model writes, which the tools and the checks run, cannot read it, print it, or write it into a folder that is kept. The workflow is started by hand only, by who can write to the repository; a pull request does not start it:

```sh
gh secret set DEEPSEEK_API_KEY
gh workflow run measure.yml -f provider=deepseek -f model=deepseek-flash -f runs=3
```

The model is asked through the Messages API, at Anthropic's address or at DeepSeek's, which speaks it too; each provider reads its key from its own variable of the environment, and the key goes to that address only. A model that thinks before it answers gets what it thought back in the turns after, as a model that calls tools needs. The table has a row for each model, so two providers are compared on the same tasks.

The sessions run together, `--parallel` at once (4 unless said). Each task's folder is kept under `measure/work/`, to read what the agent wrote, with its part of what was said beside it in `<run>.transcript.json`; each run counts the kinds of the mistakes its checks found. `bun measure/digest.ts` prints each tool a model called with the start of its answer, the files it wrote, and the kinds, and the workflow prints it in its log. The results go to `measure/results/`, and the report writes the table below from all of them. A run costs the tokens of up to 40 turns of the model.

## Results

Three runs of each task in each language with `deepseek-flash`, on 10 December 2026, after the screens became views (roadmap 3.9), by the workflow `Measure` at commit `e3b0ddd`:

<!-- measure:begin -->
| Model | Task | Language | Runs | Compiles | Checks passed | Leaks | Failed checks per run | Leaks refused per run | Turns per run | Tokens per run |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| deepseek-flash | bookings | skelpy | 3 | 3 of 3 | 18 of 18 | 0 | 2.3 | 1.0 | 21.3 | 56306.3 |
| deepseek-flash | bookings | typescript | 3 | 3 of 3 | 18 of 18 | 0 | 1.3 | 0.0 | 8.0 | 9213.0 |
| deepseek-flash | notes | skelpy | 3 | 3 of 3 | 12 of 12 | 0 | 2.3 | 0.0 | 25.3 | 53117.7 |
| deepseek-flash | notes | typescript | 3 | 3 of 3 | 12 of 12 | 0 | 0.0 | 0.0 | 4.7 | 10439.0 |
| deepseek-flash | stock | skelpy | 3 | 3 of 3 | 9 of 9 | 0 | 1.0 | 0.0 | 11.7 | 20999.3 |
| deepseek-flash | stock | typescript | 3 | 3 of 3 | 9 of 9 | 0 | 0.0 | 0.0 | 5.0 | 4672.7 |
<!-- measure:end -->

Every program compiled and passed every hidden check, in both languages, and none leaked; two Skelpy runs of the bookings wrote a leak the compiler refused, three in all, and then wrote it so it did not leak. Skelpy took 2.3 to 5.4 times the turns of TypeScript, and 4.5 to 6.1 times the tokens.

The two runs before it, on the same day, are why the compiler changed in between. The first passed every hidden check too, and showed agents losing turns to a message that gave no help; the second had two Skelpy runs that did not compile, in 40 turns, because a word on the line after an amount was read as its currency, so two `own` values on two lines did not compile. Both were fixed before this run, with help for a prop outside `props(...)`, the export written out for a name another file reads, and a manifest or a view checked as its program. What the agents still spend turns on: a name a view reads that its module does not export, in every run, and a list inside a row walked by a `for` in a screen, which a screen does not do.

## What it does not say yet

Three tasks are few: the tasks grow with what the first numbers show. The TypeScript arm has no framework and no database, as the Skelpy arm has none; a comparison with a framework is another measure. Three runs of one model are few too, and the turns vary from one run to the next by a factor of two. The phase 3 steps of the [roadmap](roadmap.md) are to be reordered by what the numbers show.
