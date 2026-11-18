# terminalert

Reminders for the terminal — half calendar, half to-do list. You keep reminders in plain files,
one topic per file (`bills.toml`, `birthday.toml`, …), and terminalert tells you what is due: what's
coming up, what's due today, and what is still waiting to be done.

## Features

- **One file per topic, one reminder per row**: when it's due, and what to remind of.
- **Any rhythm**: a date (`2026-11-20`, or `04-12` every year), a short form (`daily`, `mon,thu`,
  `20th`, `last`), an ISO 8601 repeat (`R/2028-07-14/P4Y`, every 4 years) or cron.
- **What is due, at a glance**: reminders coming up and due today, listed; chores and must-do
  reminders counted per topic, overdue ones marked.
- **Mark reminders done or skipped**, in a form or by name, and undo it. Nothing is deleted: a
  finished reminder moves to its topic's `.done` file.
- **New topics in a few lines**, every setting shown at its default; any topic's file opened in
  your editor, its problems told once you close it.
- **Schedules in words**, with their next dates, so you can check a file says what you meant.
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
terminalert undo                        # take a mark back
terminalert edit                        # open a topic's file in $EDITOR — or make a new one
```

`--folder DIR` reads another folder: `terminalert schedule --folder DIR`.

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
  Dana     every year on the 12th of April, since Thursday 12 April 1990
           next: Mon 12 Apr 2027, Wed 12 Apr 2028, Thu 12 Apr 2029
  Grandpa  every year on the 3rd of November
           next: Wed 3 Nov 2027, Fri 3 Nov 2028, Sat 3 Nov 2029
```

bashrs carries terminalert as `remind`, `remind_mark`, `remind_undo`, `remind_schedule` and
`remind_edit`, over `~/.bashrs/user-custom/terminalert/`, and shows what is due as a terminal
opens.

## License

GPL-3.0-only — see `LICENSE`.
