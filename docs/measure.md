# The measure

Skelpy says that a program an AI writes in it is safer than the same program written in TypeScript: the compiler refuses what would leak a person's data, change two rows apart, or let anyone do what only the owner may. Without a number that is a slogan. This is how the number is made (roadmap 2.3), in `measure/`.

## How it is made

**The tasks** (`measure/tasks.json`, which the checks of both languages read) are asked as a person asks them, "a small restaurant takes bookings ... nobody else ever sees a guest's name or phone", with a contract that names what the checks will call: in Skelpy the effects and the state, in TypeScript the routes of a `handle(request)`. Three tasks for now: a stock with an owner, bookings with personal data and seats taken by a crossing, and private notes with a public count and `forget`. A Skelpy program is a folder, as a program with screens is since roadmap 3.9: `app.sky`, a `sky.json` that names it, and its screen as a `.skyview`; the runs before 3.9 asked for one file with its screen in it.

**A run** (`measure/agent.ts`) gives one task in one language to a model, in an empty folder, for at most 40 turns. Both languages get the same model, the same words, and the same turns, and the tools each has: Skelpy the tools of `skelpy mcp`, served by the command of the Rust build as an agent's client starts it (its documentation by section, check, test, map), and the files; TypeScript the files, the type checker in strict mode, and `node --test`. The TypeScript runs on Node 24, which runs it by erasing its types, and the type checker holds it to that: an `enum` or an import of a type not said as one is a mistake there, as it is a failure at run time. The runs before 17 December 2026 ran their TypeScript on Bun, with `bun test`. Neither sees the checks.

**What the model knows before it starts.** A model has read a great deal of TypeScript, and little or no Skelpy: it learns Skelpy in the run, from the documentation the tools give, and it starts TypeScript knowing it. So the two languages do not start even, and the measure says how much of the difference is that:

- *Correctness* (compiles, checks, leaks) leans toward TypeScript. When Skelpy does as well, the result is conservative for Skelpy.
- *Turns and tokens* hold the learning too. Each run counts apart its turns before the model first writes a file, with their tokens, which in Skelpy are mostly reading the documentation, and the table gives the turns after that apart.
- *A session* gives the tasks of one language one after the other in one conversation, each in a new empty folder with its own 40 turns. The first task is done **cold**; the ones after it **warm**, by a model that has learned the language on the tasks before, as a person who has written one program in it. Run *i* starts at task *i*, so with as many runs as tasks each task is once cold and otherwise warm, in both languages, and TypeScript gets the same sessions. `--alone` gives each task a conversation of its own, as the runs before December 2026 did.
- What is left: a warm model has practised Skelpy on two programs, and TypeScript for years. The warm numbers are the nearer comparison, not an even one.

**The checks** are hidden, the same in both languages, and run on what was written when the agent is done: whether it compiles, whether each behaviour holds (the eleventh buy is refused, a party too large takes no seats), and apart, whether something leaked: another guest's window holding a name or a phone, a forgotten note still kept. A TypeScript program with type errors still runs, and its checks are counted; a Skelpy program that does not compile runs nothing, and passes nothing. The checks of Skelpy run the program as a world of the Rust build (`measure/checks/`), calling its effects as people and as the operator and reading what each window is sent; those of TypeScript call its `handle` (`measure/tasks.ts`). A check that could not run, a crash or a route that is not there, is a failure and not a leak.

**The counts on the way**: how many checks the agent ran and how many failed, how many leaks the Skelpy compiler refused (`personal-leak`), turns, the turns before the first file, the calls that show the program's rules for a person to review (the map, a screen's surface, the record of processing, why a value reaches a screen), which Skelpy's instructions ask for at the end and TypeScript has none of, how many answers were cut at the length limit, and tokens. A turn reads the whole conversation again, and a warm task carries every task before it, so the tokens of a task are those it added: what the model read that was not in its provider's cache, and what it wrote. What it read again from the cache is counted apart, and a provider bills it for less. The prompt is marked for Anthropic's cache; DeepSeek caches on its own. Runs before December 2026 did not count what was read again, and their cells for it say `-`.

**The checks are checked.** Each task has a reference program in each language, in `measure/reference/`, which passes every check, and the tests of this repository change each one into a program with a known mistake, such as a route that shows every booking, and see the check fail: those of Skelpy in `measure/checks/tests/`, the others in `measure/measure.test.ts`, which `node --test measure/measure.test.ts` runs, as CI does. A run with a scripted model that writes the reference shows the loop and the score end to end.

## How to run it

```sh
npm ci --prefix scripts
cargo build --release -p skelpy -p skelpy-measure
ANTHROPIC_API_KEY=... node measure/run.ts --model <model> --runs 3
DEEPSEEK_API_KEY=... node measure/run.ts --provider deepseek --model deepseek-flash --runs 3 --parallel 4
node measure/report.ts
```

On GitHub, the workflow `Measure` runs the same by hand, with the key as a secret of the repository (`DEEPSEEK_API_KEY` or `ANTHROPIC_API_KEY`), and keeps the results, the folders of the runs, and the table as an artifact. The key is held by the model alone: it is taken out of the environment before the first run, so the code a model writes, which the tools and the checks run, cannot read it, print it, or write it into a folder that is kept. The workflow is started by hand only, by who can write to the repository; a pull request does not start it:

```sh
gh secret set DEEPSEEK_API_KEY
gh workflow run measure.yml -f provider=deepseek -f model=deepseek-flash -f runs=3
```

The model is asked through the Messages API, at Anthropic's address or at DeepSeek's, which speaks it too; each provider reads its key from its own variable of the environment, and the key goes to that address only. A model that thinks before it answers gets what it thought back in the turns after, as a model that calls tools needs. The table has a row for each model, so two providers are compared on the same tasks.

The sessions run together, `--parallel` at once (4 unless said). Each task's folder is kept under `measure/work/`, to read what the agent wrote, with its part of what was said beside it in `<run>.transcript.json`; each run counts the kinds of the mistakes its checks found. `node measure/digest.ts` prints each tool a model called with the start of its answer, the files it wrote, and the kinds, and the workflow prints it in its log. The results go to `measure/results/`, and the report writes the table below from all of them. A run costs the tokens of up to 40 turns of the model.

## Results

Three sessions of each language with `deepseek-flash`, on 10 December 2026, by the workflow `Measure` at commit `38c4fb3`: each task once cold and twice warm, in both languages. The results are in `measure/results/`, and the table is written from them:

<!-- measure:begin -->
| Model | Task | Language | Start | Runs | Compiles | Checks passed | Leaks | Failed checks per run | Leaks refused per run | Turns before writing | Turns per run | Review calls per run | Tokens per run | Read again per run |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| deepseek-flash | bookings | skelpy | cold | 1 | 1 of 1 | 6 of 6 | 0 | 1.0 | 0.0 | 5.0 | 23.0 | 6.0 | 70914 | 1157248 |
| deepseek-flash | bookings | skelpy | warm | 2 | 2 of 2 | 12 of 12 | 0 | 1.0 | 0.5 | 1.0 | 12.5 | 2.5 | 20424 | 539648 |
| deepseek-flash | bookings | typescript | cold | 1 | 1 of 1 | 6 of 6 | 0 | 2.0 | 0.0 | 1.0 | 7.0 | 0.0 | 9649 | 38528 |
| deepseek-flash | bookings | typescript | warm | 2 | 2 of 2 | 12 of 12 | 0 | 2.0 | 0.0 | 1.0 | 8.5 | 0.0 | 15662 | 140352 |
| deepseek-flash | notes | skelpy | cold | 1 | 1 of 1 | 4 of 4 | 0 | 1.0 | 0.0 | 6.0 | 25.0 | 2.0 | 39193 | 722432 |
| deepseek-flash | notes | skelpy | warm | 2 | 2 of 2 | 8 of 8 | 0 | 1.5 | 0.0 | 1.5 | 12.5 | 3.0 | 19230 | 879808 |
| deepseek-flash | notes | typescript | cold | 1 | 1 of 1 | 4 of 4 | 0 | 2.0 | 0.0 | 1.0 | 6.0 | 0.0 | 9665 | 31360 |
| deepseek-flash | notes | typescript | warm | 2 | 2 of 2 | 8 of 8 | 0 | 0.0 | 0.0 | 0.5 | 5.0 | 0.0 | 6735 | 72128 |
| deepseek-flash | stock | skelpy | cold | 1 | 1 of 1 | 3 of 3 | 0 | 1.0 | 0.0 | 3.0 | 12.0 | 2.0 | 21494 | 188672 |
| deepseek-flash | stock | skelpy | warm | 2 | 2 of 2 | 6 of 6 | 0 | 1.5 | 0.0 | 0.5 | 10.5 | 1.5 | 5768 | 614720 |
| deepseek-flash | stock | typescript | cold | 1 | 1 of 1 | 3 of 3 | 0 | 0.0 | 0.0 | 0.0 | 3.0 | 0.0 | 2783 | 5760 |
| deepseek-flash | stock | typescript | warm | 2 | 2 of 2 | 6 of 6 | 0 | 1.0 | 0.0 | 1.0 | 5.0 | 0.0 | 5459 | 70656 |

Skelpy over TypeScript, in times:

| Model | Start | Tasks | Turns | Turns after writing | Tokens |
| --- | --- | --- | --- | --- | --- |
| deepseek-flash | cold | 3 | 3.3 to 4.2 | 3.0 to 3.8 | 4.1 to 7.7 |
| deepseek-flash | warm | 3 | 1.5 to 2.5 | 1.5 to 2.5 | 1.1 to 2.9 |
<!-- measure:end -->

Every program compiled and passed every hidden check, in both languages, and none leaked; one Skelpy run of the bookings wrote a leak the compiler refused, and then wrote it so it did not leak. No run was lost to the model's API, and no answer was cut.

**What learning costs.** A cold Skelpy task spent 3 to 6 turns before it wrote a file, reading the documentation, where TypeScript spent 0 or 1; warm, Skelpy spent 0.5 to 1.5, as TypeScript does. Cold, Skelpy took 3.3 to 4.2 times the turns of TypeScript and 4.1 to 7.7 times the tokens; warm, 1.5 to 2.5 times the turns and 1.1 to 2.9 times the tokens, the stock 5768 tokens against 5459. So the most of what Skelpy costs more, cold, is learning it, and it is paid once.

**What is left warm.** Two things, about evenly. Reviews: a warm Skelpy run made 1.5 to 3 calls that show its rules to the person, the map, a screen's surface, and the record of processing, as its instructions ask and as TypeScript has no tool for. And mistakes, about one or two failed checks a run, as TypeScript has too: over the 9 Skelpy tasks the first mistake of a check was a kind written `List<Slot>` three times, a name a view imports that its file does not export three times, each now one mistake that `check --fix` mends, and once each a block after `expect reject`, a personal value sent on, a field kept for a purpose used without it, a view's setup given a word it does not take, and a name not known. No mistake came back from the runs before as it was: each of those is said now with what to write.

The runs before, on the same day, are why the compiler and the measure changed in between. The first, each task its own conversation, showed Skelpy taking 2.3 to 5.4 times the turns of TypeScript and 4.5 to 6.1 times the tokens, learning and mistakes together. The second, the first in sessions, found a name not exported said twice, once falsely. The third found `List<Slot>` said one at a time, a purpose's name taken from the names of values, a `map` without `where`, and messages that did not say where to mend. Two more found the measure's own faults: a connection the API cut ended a session and was counted as a program that did not compile, and an answer cut at the length limit ended a run with nothing written. Each was mended before this run.

## What it does not say yet

Three tasks are few: the tasks grow with what the first numbers show. The TypeScript arm has no framework and no database, as the Skelpy arm has none; a comparison with a framework is another measure. Three runs of one model are few too, and the turns vary from one run to the next by a factor of two. The phase 3 steps of the [roadmap](roadmap.md) are to be reordered by what the numbers show.
