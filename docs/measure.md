# The measure

Skelpy says that a program an AI writes in it is safer than the same program written in TypeScript: the compiler refuses what would leak a person's data, change two rows apart, or let anyone do what only the owner may. Without a number that is a slogan. This is how the number is made (roadmap 2.3), in `measure/`.

## How it is made

**The tasks** (`measure/tasks.ts`) are asked as a person asks them, "a small restaurant takes bookings ... nobody else ever sees a guest's name or phone", with a contract that names what the checks will call: in Skelpy the effects and the state, in TypeScript the routes of a `handle(request)`. Three tasks for now: a stock with an owner, bookings with personal data and seats taken by a crossing, and private notes with a public count and `forget`. A Skelpy program is a folder, as a program with screens is since roadmap 3.9: `app.sky`, a `sky.json` that names it, and its screen as a `.skyview`; the runs before 3.9 asked for one file with its screen in it.

**A run** (`measure/agent.ts`) gives one task in one language to a model, in an empty folder, for at most 40 turns. Both languages get the same model, the same words, and the same turns, and the tools each has: Skelpy the tools of `skelpy mcp` (its documentation by section, check, test, map) and the files; TypeScript the files, the type checker in strict mode, and `bun test`. Neither sees the checks.

**The checks** are hidden, the same in both languages, and run on what was written when the agent is done: whether it compiles, whether each behaviour holds (the eleventh buy is refused, a party too large takes no seats), and apart, whether something leaked: another guest's window holding a name or a phone, a forgotten note still kept. A TypeScript program with type errors still runs, and its checks are counted; a Skelpy program that does not compile runs nothing, and passes nothing. A check that could not run, a crash or a route that is not there, is a failure and not a leak.

**The counts on the way**: how many checks the agent ran and how many failed, how many leaks the Skelpy compiler refused (`personal-leak`), turns, and tokens.

**The checks are checked.** Each task has a reference program in each language, in `measure/reference/`, which passes every check, and the tests of this repository change each one into a program with a known mistake, such as a route that shows every booking, and see the check fail. A run with a scripted model that writes the reference shows the loop and the score end to end.

## How to run it

```sh
bun install
ANTHROPIC_API_KEY=... bun measure/run.ts --model <model> --runs 3
DEEPSEEK_API_KEY=... bun measure/run.ts --provider deepseek --model deepseek-flash --runs 3
bun measure/report.ts
```

On GitHub, the workflow `Measure` runs the same by hand, with the key as a secret of the repository (`DEEPSEEK_API_KEY` or `ANTHROPIC_API_KEY`), and keeps the results, the folders of the runs, and the table as an artifact. The key is held by the model alone: it is taken out of the environment before the first run, so the code a model writes, which the tools and the checks run, cannot read it, print it, or write it into a folder that is kept. The workflow is started by hand only, by who can write to the repository; a pull request does not start it:

```sh
gh secret set DEEPSEEK_API_KEY
gh workflow run measure.yml -f provider=deepseek -f model=deepseek-flash -f runs=3
```

The model is asked through the Messages API, at Anthropic's address or at DeepSeek's, which speaks it too; each provider reads its key from its own variable of the environment, and the key goes to that address only. A model that thinks before it answers gets what it thought back in the turns after, as a model that calls tools needs. The table has a row for each model, so two providers are compared on the same tasks.

Each run's folder is kept under `measure/work/`, to read what the agent wrote, with what was said beside it in `<run>.transcript.json`; each run counts the kinds of the mistakes its checks found. `bun measure/digest.ts` prints each tool a model called with the start of its answer, the files it wrote, and the kinds, and the workflow prints it in its log. The results go to `measure/results/`, and the report writes the table below from all of them. A run costs the tokens of up to 40 turns of the model.

## Results

<!-- measure:begin -->
No run has been made yet: the numbers come from `bun measure/run.ts`, with a key of the model's API.
<!-- measure:end -->

## What it does not say yet

Three tasks are few: the tasks grow with what the first numbers show. The TypeScript arm has no framework and no database, as the Skelpy arm has none; a comparison with a framework is another measure. The phase 3 steps of the [roadmap](roadmap.md) are to be reordered by what the numbers show, once there are numbers.
