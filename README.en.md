# jk_trans

[한국어](README.md) | English

A rule-based Japanese-to-Korean translator written in Rust. It runs offline on the CPU.

| Japanese | Output |
|---|---|
| 昨日は雨が降らなかったので、家で勉強しました。 | 어제는 비가 오지 않아서, 집에서 공부했습니다. |
| 美味しいケーキを食べたい! | 맛있는 케이크를 먹고 싶어! |
| 彼は約束を守らなければならなかった。 | 그는 약속을 지켜야 했다. |

To use jk_trans locally, use the [anemone_rs](https://github.com/gembleman/anemone_rs) program.

## Benchmarks

Quality was measured with 1.0.1 on 2026-12-25, speed and memory with 1.0.0 on 2026-12-24. All translators were compared on the same 300 lines per set, 600 in total. Gemma 4 translated with reasoning turned off. Errors found in these lines were also fixed while jk_trans was developed, so the gaps may be smaller on unseen text.

### Progress by version

![jk_trans scores by version](docs/benchmark.en.svg)

| Version | Average major errors | Major errors (dialogue) | Major errors (literary) | Word F1 (dialogue) | Word F1 (literary) | chrF++ (dialogue) | chrF++ (literary) |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1.0.1 | 16.7 % | 12.0 % | 21.3 % | 0.470 | 0.700 | 23.7 | 50.4 |
| 1.0.0 | 17.3 % | 12.7 % | 22.0 % | 0.467 | 0.697 | 23.7 | 49.9 |

All versions were measured on the same 600 lines with the same judge.

### Comparison with other translators

**Ranking** (by the average major error rate of the two sets, lowest first; the columns on the right are the rank in each metric)

| Rank | Translator | Average major errors | Major errors (dialogue) | Major errors (literary) | Word F1 (dialogue) | Word F1 (literary) | chrF++ (dialogue) | chrF++ (literary) |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | Claude Sonnet 5.6 | 3.2 % | 2 | 2 | 2 | 1 | 2 | 1 |
| 1 | Gemma 4 31B | 3.2 % | 3 | 1 | 3 | 3 | 3 | 3 |
| 3 | Gemma 4 26B A4B | 3.7 % | 1 | 4 | 4 | 4 | 4 | 5 |
| 4 | DeepL | 3.8 % | 4 | 2 | 1 | 6 | 1 | 7 |
| 5 | jk_trans | 16.7 % | 5 | 5 | 5 | 2 | 5 | 2 |
| 6 | hdTrans | 29.2 % | 6 | 6 | 6 | 5 | 6 | 4 |
| 7 | eztrans64 (ezTrans + Ehnd) | 34.8 % | 7 | 7 | 7 | 7 | 7 | 6 |

**Scores**

| Translator | Major errors (dialogue) | Major errors (literary) | Word F1 (dialogue) | Word F1 (literary) | chrF++ (dialogue) | chrF++ (literary) |
|---|---:|---:|---:|---:|---:|---:|
| Claude Sonnet 5.6 | 2.3 % | 4.0 % | 0.501 | 0.712 | 28.3 | 54.6 |
| Gemma 4 31B | 2.7 % | 3.7 % | 0.492 | 0.656 | 27.7 | 46.5 |
| Gemma 4 26B A4B | 2.0 % | 5.3 % | 0.489 | 0.655 | 27.0 | 45.4 |
| DeepL | 3.7 % | 4.0 % | 0.517 | 0.622 | 29.5 | 41.9 |
| jk_trans | 12.0 % | 21.3 % | 0.470 | 0.700 | 23.7 | 50.4 |
| hdTrans | 25.0 % | 33.3 % | 0.428 | 0.644 | 21.5 | 46.1 |
| eztrans64 (ezTrans + Ehnd) | 34.0 % | 35.7 % | 0.382 | 0.611 | 19.7 | 43.3 |

- **Major errors**: the share of lines that an LLM judge (`liquid/d1.3` by Liquid AI, probability 0.65 or higher), shown the source and a reference translation, marked as seriously wrong; lower is better. The gaps between jk_trans and hdTrans or eztrans64 are all outside the margin of error. The averages of the top four differ by at most 4 of 600 lines, so they are practically equal.
- **Word F1**, **chrF++**: how well words and characters match a reference translation; higher is better.

**Speed and memory**: time to translate 20,000 lines (about 520,000 characters), start-up included, and peak memory use, on an AMD Ryzen 9 3900X (12 cores, 24 threads, 3.8 GHz base clock).

| Threads | Time | Average characters per second | Peak memory |
|---:|---:|---:|---:|
| 1 | 11.1 s | about 47,000 | 484 MiB |
| 4 | 3.4 s | about 155,000 | 497 MiB |
| 23 | 1.2 s | about 423,000 | 585 MiB |

## AI tokens used in development

The logs that remain up to 2026-12-24 add up to about **77.2 billion tokens**, 94 % of which are cache reads, where the same context is read again. Figures are in billions of tokens, rounded; <0.1 is under 0.1 billion.

| Use | New input | Cache write | Cache read | Output | Total |
|---|---:|---:|---:|---:|---:|
| Development (Claude Code) | <0.1 | 1.9 | 67.7 | 0.7 | 70.4 |
| Development (Codex) | 0.2 | – | 4.6 | <0.1 | 4.8 |
| Corpus translation (API) | 0.4 | <0.1 | 0.3 | 1.0 | 1.8 |
| Quality and alignment judging (API) | 0.3 | – | – | <0.1 | 0.3 |
| Total | 0.9 | 1.9 | 72.7 | 1.8 | 77.2 |

By model and reasoning effort. Effort shares are of that model's total tokens; shares under 1 % are left out. Within each use and vendor, the newest models come first.

| Use | Model | Tokens | Effort |
|---|---|---:|---|
| Development | Claude Opus 5.6 | 5.2 | medium 100 % |
| Development | Claude Sonnet 5.6 | 3.3 | high 43 %, medium 36 %, xhigh 21 % |
| Development | Claude Fable 5.2 | 0.4 | high 67 %, xhigh 20 %, medium 13 % |
| Development | Claude Fable 5.1 | 0.1 | high 100 % |
| Development | Claude Opus 5.5 | 23.6 | medium 97 %, xhigh 3 % |
| Development | Claude Sonnet 5.5 | 28.4 | medium 51 %, xhigh 48 % |
| Development | Claude Haiku 5.5 | 9.4 | xhigh 86 %, medium 13 % |
| Development | GPT-6.3 Astra | 0.7 | high 61 %, medium 38 %, xhigh 1 % |
| Development | GPT-6.2 Sol | 0.2 | high 68 %, medium 32 % |
| Development | GPT-6.1 Sol | 1.3 | high 85 %, medium 14 % |
| Development | GPT-6.1 Terra | <0.1 | high 100 % |
| Development | GPT-6 Astra | <0.1 | medium 96 %, low 4 % |
| Development | GPT-6 Luna | 0.3 | high 100 % |
| Development | GPT-5.6 Sol | 0.5 | medium 93 %, high 5 %, low 2 % |
| Development | GPT-5.6 Luna | 1.7 | high 55 %, xhigh 29 %, max 12 %, low 2 %, medium 1 % |
| Translation | Claude Sonnet 5.5 | <0.1 | not set |
| Translation | Claude Haiku 5.5 | 1.8 | high 97 %, the rest in trials of other settings |
| Judging | Jev 1.16 | 0.1 | – |
| Judging | Jev 1.14 | 0.2 | – |
| Judging | Liquid d1.3 | 0.1 | – |
