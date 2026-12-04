# terminalert

Reminders for the terminal — half calendar, half to-do list. You keep reminders in plain files,
one topic per file (`bills.toml`, `birthday.toml`, …), and terminalert tells you what is due: what's
coming up, what's due today, and what is still waiting to be done.

## Features

- **One file per topic, one reminder per row**: when it's due, and what to remind of.
- **Any rhythm**: a date (`2026-11-20`, or `04-12` yearly), a short form (`daily`, `mon,thu`,
  `20th`, `last`), an ISO 8601 repeat (`R/2028-07-14/P4Y`, every 4 years) or cron.
- **What is due, at a glance**: reminders coming up and due today, listed; chores and sticky
  reminders counted per topic, overdue ones marked.
- **Mark reminders done or skipped**, in a form or by name — the to-dos whose dates went by
  unmarked too, to set the record right. Nothing is deleted: a finished reminder moves to its
  topic's `.done` file — and `done` lists what was marked (a recurring reminder's round as
  handled or postponed), to undo any of it.
- **Settings in a form**: a topic's settings stepped through with ←/→ and written to its file — a
  new topic named there too, made from the template — then the file opened in your editor, its
  problems told once you close it.
- **Everything ahead, grouped**: every reminder by when it comes next — overdue, today, within 3
  days, a week, a month, 3 months, a year, later — the chores after, and the to-dos whose dates
  went by unmarked, missed; most urgent first in each group.
- **Schedules in words**: with `--words`, each timing is spelled out with its next dates —
  coloured by what is due — so you can check a file says what you meant. `annotate` writes those
  words into the file as annotations, after each reminder and each setting — "(default)" first
  for a setting at its default — and keeps them current; unlike a note, an annotation never
  shows in alerts.
- **Years counted** for birthdays and anniversaries: `Dana (36 years)`.

## Tech Stack Setup

terminalert is written in Rust, 1.88 or newer. Install Rust with [rustup](https://rustup.rs/):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

The first build fetches its dependencies, one of them from GitHub, so it needs `git` and a
network connection. terminalert runs on Linux.

## How to Run

Build and install the `terminalert` command, from this folder:

```sh
cargo install --path .
```

It reads the reminder files in `$TERMINALERT_CONFIG_DIR`, else `$XDG_CONFIG_HOME/terminalert`,
else `~/.config/terminalert`. Start from the examples — `examples/` holds practical files, and
`template.toml` explains every setting and timing:

```sh
mkdir -p ~/.config/terminalert
cp examples/birthday.toml examples/routine.toml ~/.config/terminalert/
```

Then:

```sh
terminalert                             # what is due (the same as `terminalert show`)
terminalert schedule                    # every reminder, grouped by when it comes next
terminalert schedule birthday           # one topic's, grouped the same way
terminalert schedule birthday --words   # each timing in words, with its next dates
terminalert annotate --all              # write each setting's and timing's words after it
terminalert mark                        # mark reminders done or skipped, in a form
terminalert mark routine "Water the plants" --skipped   # or by name
terminalert done                        # what was marked: tick to undo (listed when piped)
terminalert edit                        # a topic's settings, then its file in $EDITOR — or a new one
```

`--folder DIR` reads another folder: `terminalert schedule --folder DIR`. `show` and `schedule`
colour a terminal's output; `--color always` keeps the colours when it's piped, `--color never`
leaves them out.

What is due reads like this — one reminder as a sentence, several as a table — with the counted
ones after:

```
When            Topic    Reminder
today           routine  Water the plants
today at 18:00  routine  Piano lesson
today           routine  Pack the lunchboxes

You have 2 pending reminders for housefix.
```

The schedule, like this:

```
Today
  today                          routine   Water the plants
  today                          routine   Pack the lunchboxes
  today at 18:00                 routine   Piano lesson
Within 1 week
  in 4 days                      routine   Take out the trash
  in 4 days                      routine   Clean the windows
Within 1 year
  in 4 months · Mon 2027-04-12   birthday  Dana (37 years)
  in 11 months · Wed 2027-11-03  birthday  Grandpa
```

A to-do whose date went by unmarked comes last, under *Missed*, its date dimmed: the latest 40,
the latest first, then a count of any older ones. `mark`'s form offers the same 40 apart from the
rest, each stepped with ←/→ from missed to done or skipped — to set the record right after the
fact.

And a topic's, spelled out — `terminalert schedule birthday --words`:

```
birthday.toml — recurring, not sticky, notice 1 week, urgency 3 (soon)
  Dana     yearly, on April 12th, since Thu 1990-04-12
           next: Mon 2027-04-12, Wed 2028-04-12, Thu 2029-04-12
  Grandpa  yearly, on November 3rd
           next: Wed 2027-11-03, Fri 2028-11-03, Sat 2029-11-03
```

`annotate` writes the same words into the files — the topics named, or `--all` — as
annotations: opened by `#:`, lined up after each setting and reminder with no comment yet, and
kept current each time it runs. Unlike a `#` note, an annotation never shows in alerts.
`--explicit` first writes the settings a file leaves out, at their defaults; `--force` writes over
the `#` comments there are too, your own notes. `terminalert annotate routine --explicit`:

```
recurring = true  #: reminders repeat, each by its timing
notice = "1 day"  #: (default) starts reminding 1 day ahead of a date
sticky = false    #: (default) stops once its date has passed
urgency = 3       #: (default) soon

pending = '''
# Timing          Reminder
daily             Water the plants     #: daily
mon               Take out the trash   #: weekly, on Monday
mon,thu 18:00     Piano lesson         #: weekly, on Mon/Thu, at 18:00
```

bashrs carries terminalert as `remind`, `remind_mark`, `remind_done`, `remind_schedule`,
`remind_edit` and `remind_annotate`, over `~/.bashrs/user-custom/terminalert/`, and shows what is
due as a terminal opens.

### The words it uses

A **topic** is a file of reminders — `bills.toml` is "bills" — and a **reminder** one of its
rows. In a recurring topic a reminder comes back by its timing, one **round** at a time; in any
other it is a **to-do**, put away once marked, and a **chore** is a to-do with no timing (`-`).
`template.toml` explains the settings: `recurring`, `notice`, `sticky`, `urgency`.

What a reminder is now:

- **upcoming** — its date is near: within its topic's notice.
- **due today** — its date is today.
- **overdue** — its date went by unmarked, in a sticky topic: it keeps reminding until you mark
  it.
- **missed** — a to-do whose date went by unmarked, in a topic that isn't sticky: it stops
  reminding, and has no date to come. The schedule lists it last; `mark` can still mark it. (A
  recurring reminder is never missed: it waits for its next round.)
- **pending** — waiting for you to mark it. A chore always is; `show` counts each topic's pending
  reminders — its chores, and its sticky reminders from their notice on: "You have 2 pending
  reminders for bills (1 overdue)".

How it was marked, as `done` lists it:

- **done**, **skipped** — a to-do, or a recurring reminder marked *for good*: out of its file, kept
  in its `.done` record.
- **handled**, **postponed** — a round of a recurring reminder, marked done or skipped: the
  reminder stays, for its next round.

## License

GPL-3.0-only — see `LICENSE`.
