# terminalert

Reminders for the terminal — half calendar, half to-do list. You keep reminders in plain files,
one topic per file (`bills.toml`, `birthday.toml`, …), and terminalert tells you what is due: what's
coming up, what's due today, and what is still waiting to be done.

## Features

- **One file per topic, one reminder per row**: when it's due, and what to remind of.
- **Any rhythm**: a date (`2026-11-20`, or `04-12` yearly), a short form (`daily`, `mon,thu`,
  `20th`, `last`), an ISO 8601 repeat (`R/2028-07-14/P4Y`, every 4 years) or cron.
- **What is due, at a glance**: reminders coming up and due today, listed; chores and must-do
  reminders counted per topic, overdue ones marked.
- **Mark reminders done or skipped**, in a form or by name. Nothing is deleted: a finished
  reminder moves to its topic's `.done` file — and `done` lists what was marked (a recurring
  reminder's round as handled or postponed), to undo any of it.
- **New topics in a few lines**, every setting shown at its default; any topic's file opened in
  your editor, its problems told once you close it.
- **Schedules in words**, with their next dates — coloured by what is due — so you can check a
  file says what you meant.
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
terminalert schedule birthday           # each timing in words, with its next dates
terminalert mark                        # mark reminders done or skipped, in a form
terminalert mark routine "Water the plants" --skipped   # or by name
terminalert done                        # what was marked: tick to undo (listed when piped)
terminalert edit                        # open a topic's file in $EDITOR — or make a new one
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

A schedule, like this:

```
birthday.toml — recurring, not sticky, notice 1 week, urgency 3 (soon)
  Dana     yearly, on April 12th, since Thu 1990-04-12
           next: Mon 2027-04-12, Wed 2028-04-12, Thu 2029-04-12
  Grandpa  yearly, on November 3rd
           next: Wed 2027-11-03, Fri 2028-11-03, Sat 2029-11-03
```

bashrs carries terminalert as `remind`, `remind_mark`, `remind_done`, `remind_schedule` and
`remind_edit`, over `~/.bashrs/user-custom/terminalert/`, and shows what is due as a terminal
opens.

## License

GPL-3.0-only — see `LICENSE`.
