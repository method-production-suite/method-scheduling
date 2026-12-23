# Method Schedule user guide

A short guide for the person who schedules the film. It covers what you need on the first
day and where to look after that. The app shows this same guide under Help > User Guide.

## Getting started

Choose **Help > Open Sample**. It opens *Field Station*, an invented feature: 90 scenes,
nine cast (one of them never speaks), 18 shoot days at three locations with a company move,
a second unit for a day, something in every breakdown category, banners, call times and
red flags. The first time the app starts with nothing to open, it shows you this sample on
its own. It opens as a new, untitled schedule, so nothing you try in it changes what the
app ships. Move strips, break days
again, look at the day out of days, print a report. When you want to keep it, Save asks
where.

To start your own:

- **File > New** gives an empty schedule with the usual categories (Cast, Background,
  Stunts, Hand props and the rest).
- **File > Import Script** reads a Fountain (`.fountain`) or `.fdx` script, or a script
  scenes file (`.mscenes`, the format Method Storyteller's coming export writes): one
  breakdown sheet per scene, its heading split into I/E, set and time of day, its length in
  eighths and the speaking characters as cast. The scenes land in the Boneyard. A script scenes file brings its own
  exact pages and lengths, story days, the characters who don't speak, the episode and act,
  and the scenes the script omits.
- **File > New from Template** starts from the setup of an earlier show (categories,
  elements, layouts, report list) without its scenes.

Set a start date on the Board tab, move the scenes out of the Boneyard onto the board,
and break them into days. Everything else (dates, the day out of days, reports) follows.

## Coming from another scheduling app

Most of what you know carries over. The words are the industry's, so they mean what you
expect:

- **Breakdown sheets** are the Breakdown tab: one sheet at a time, its header fields at
  the top and its elements in a box per category.
- **The stripboard** is the Board tab: strips, day breaks and banners, with the Boneyard
  for scenes not on the schedule. A board can have several **sub-boards** (units), each
  with its own start date and calendar.
- **Elements and categories** live on the Elements tab, with board IDs, numbering, links
  and merging.
- **The day out of days** is its own tab, with the usual codes (`SW`, `W`, `WF`, `H`,
  `WD` and `PW` around a drop, `TR` for travel, `FT` for a fitting), Explain this count
  beside it, and your own code letters under Codes.
- **Calendars** are the Calendar tab: days off each week, holidays, company travel days
  and events.
- **Reports** are the Reports tab: one-line, shooting schedule, day out of days, element
  lists, breakdowns, calendars and more, each printable and saved as PDF.

What is different:

- Method Schedule doesn't open the other app's files. Start from the script, or from a
  template of your own. Your schedule is a plain `.mtsc` file you can read, diff and keep
  in any folder.
- **Autosave is on** by default. With a file, your changes are saved a few seconds after
  you stop. Turn it off under File > Autosave if you prefer to save by hand.
- Several windows, each its own schedule, with one clipboard between them.
- Keys follow the usual ones where they don't clash with the system's. Help > Keyboard
  Shortcuts lists every one.

## The breakdown

Open a sheet by double-clicking its strip on the board, or pick the Breakdown tab. The
header fields (scene, I/E, set, time of day, pages, location, script day, unit and the
rest) sit in three tight rows. Pages are typed in eighths the usual way: `1 3/8`, `4/8`,
or `2` for two pages. **Shoot time (hours)** is how long you think the scene takes to
shoot: `1:30` or `1.5` for an hour and a half.

Each category is a small box. Type a name in a box to add an element; the names already in
the schedule are offered as you type. Cut, copy and paste move elements between sheets.
Previous and Next (`⌘[` and `⌘]`) step through the sheets.

## The board and day breaks

The Board tab shows each sub-board as its shoot days, then the Boneyard.

- **Move strips** by dragging, or with Option+Up and Option+Down. Shift-click selects a
  run, Command-click adds one.
- **Day breaks**: Board > Insert Day Break Below (`⌘D`, or `B` on the board). To break a
  whole sub-board at once, pick what limits a day (pages, shoot time or screen time), type
  the limit and choose Break. A day closes as soon as it reaches the limit, so a long scene
  can run a day over.
- **Banners** (`⌘B`) mark a company move, a block or a note, with a color and a duration
  that counts toward the day's time.
- **Strip colors** and **Strip Layout** (Board menu) set what the strips show and how
  they look. The usual colors are white for interior day, yellow for exterior day, blue
  for interior night and green for exterior night.
- **Sort Strips** sorts the strips by up to four fields.

## The calendar and events

The Calendar tab shows a month (or every week in one list) of the picked sub-board. Pick a
date to make it a working day, a day off, a holiday or a company travel day. Holidays and
travel days take no shoot day number, so later days move to the next working date.

**Events** book elements on dates: travel, fittings, rehearsals, unavailable dates,
camera tests, post-production work and anything else. Travel, fittings and rehearsals
count as work in the day out of days. The others show on the calendar only.

## The day out of days, in plain words

Each row is an element, each column a date from its first day to its last.

- **Work** days are the days its scenes are scheduled, plus travel, fittings and
  rehearsals.
- **Holds**: with holds on for an element, every working day between its first and last
  work day that it doesn't work is held, and is paid. Days off stay off and count
  nowhere.
- **Drops**: with drops on, an element gets at most one drop, in its longest gap between
  two work days, when that gap is at least its minimum (counted in calendar days,
  weekends and holidays included). A tie goes to the earlier gap. The days inside the
  drop count nowhere. The last work day before it carries a `D` (`WD`) and the day it
  comes back a `P` (`PW`). Every other gap is held.
- **Holidays** (`/`) **and company travel days** (`M`) inside the work span count as
  worked only when holds are on and they are not inside the drop.
- **An event on a held day** shows the event's code with `H` and counts as worked. An
  event at the edge of a drop takes the `D` or `P`.
- **Total** is work plus hold.

New elements start with holds and drops off. Turn them on per element with the **H** and
**D** boxes on its row, and set its minimum drop gap on the Elements tab (or a category's,
for the elements added to it later). When a count surprises
you, click it: **Explain this count** lists every gap and what became of it, and why.

## Reports and exports

The Reports tab previews exactly the pages that print. Pick a report, set its dates, paper,
header and options, then **Print** or **Save as PDF**. Copy a report to keep two versions
of it with different options. Production Info sets what the full header prints.

**File > Export** writes a report as a spreadsheet (.xlsx) or a CSV: the day out of days, the
one-line schedule, the element list, the breakdowns and more. Totals in a workbook are
working formulas.

The Plan menu has the planning tools: script revisions and the drafts they recorded (each
with its color, date and changed scenes), the Day Timeline (call to wrap, sunrise and
sunset, and each person's own call and wrap), map places for locations with an address, directions and a map picture you choose, turnarounds and
rest, crew calls (each department's call before or after the company's, set once for every
shoot day, and in the Day Timeline for one day only), call sheets (printed, saved as a PDF, or as data), schedule locks and a
suggested strip order.

## Auto-scheduling

Method Schedule can suggest an order for your strips, worked out on your computer by rules
you can check. It gives a better answer the more it knows:

1. **Hours.** Put each scene's Shoot time on its breakdown sheet.
2. **Dates.** Set the start date and the days off, and say when people and things can't
   work (Add Red Flag) or can (Available Dates), on the Elements tab.
3. **Days.** On the Board tab, choose Break by shoot time and type how long a day is.
4. **Order.** Plan > Auto-Schedule (Suggest Strip Order) shows the counts before and after.
   Apply moves the strips, and Undo takes it back. Pin Strips keeps a scene where it is, and
   Weights says what matters most.

### With an AI tool, a spreadsheet or another person

1. Plan > Export for a Scheduling Tool makes a list of your scenes, with a note saying what
   to send back. Method Schedule sends it nowhere: you choose who gets it, and they can read
   your scene numbers, sets, cast and the dates people can't work.
2. Give the file to your tool, and copy its answer.
3. Plan > Import Strip Order: paste the answer, or choose its file. You see what would
   change first. Every scene has to be there once, or the app says what is missing and
   changes nothing. Undo takes it back.

### A breakdown the same way

1. Plan > Export for a Breakdown Tool makes a list of your scenes and categories. Send your
   script with it: Method Schedule doesn't keep the script's text.
2. Plan > Import Breakdown: paste the answer, or choose its file. You see every element each
   scene would gain, and any new name that's close to one you have (Radio and Hand radio), so
   you can fix it first. It only adds, and Undo takes it all back at once.

## Red flags and conflicts

A **red flag** says an element can't work on some dates (hard) or would rather not (soft):
a range of dates, or every date before or after one. Add them on the element (Elements
tab) or for several elements at once on the Red flags tab. If it's easier to say when
someone **can** work, choose Available Dates on the element and type those dates: every other
date gets a red flag. A strip whose day breaks a flag
is marked on the board, and the Red flags tab lists every clash with its scenes.

A **conflict** is one element on the same date in two sub-boards of a board, or a travel
day, fitting or rehearsal on a day it works. The Conflicts tab lists them, with a count in
its badge.

## Merging and working together

- **Changes made outside the app.** When your schedule's file changes on disk (a sync
  folder, another computer, a colleague), nothing is written over it. The app asks:
  Load Theirs, Keep Mine, or Merge when you both changed it. Later puts the question off.
- **What Changed** (File menu) lists every change between this schedule and another file,
  or since you last saved. Revert to Backup's list has it too, for one backup.
- **Merge Changes From** brings what changed in another copy of the schedule into yours,
  against the version you both started from. Where you both changed the same thing, you
  pick yours or theirs. The result always hangs together.
- **Merge Conflicts to Review** (File menu) keeps every conflict a merge settled, with the
  file, until you mark it done: what it was, both values and which was kept. Click one to
  go to it; change it there if the other value was right.
- **With git**, `method-schedule merge-driver` does the same merge for every schedule file
  in a repository. Set it up once with `method-schedule git-setup` in the repository (or
  `method-schedule git-setup --global` for all of them), and a merge either goes through or
  marks the file for you to settle. The file stays a schedule either way: open it, check
  the conflicts under File > Merge Conflicts to Review, then `git add` it.

## The budget exchange file

**File > Export for Budget** writes one small file a budgeting app can read: shoot days by
unit, set, location and week, the date of every shoot day, and each element's work, hold,
travel, fitting, rehearsal and holiday counts, kept apart. It carries two hashes: one of
the whole schedule, and one of just the days it reports, so the budget can tell a change
in days from an edit that doesn't touch them. The command line writes the same file with
`method-schedule budget`. The format is docs/EXCHANGE.md, version 1.

## Breakdown tags from Storyteller

**Plan > Import Script with Tags** takes a Storyteller scenes file (`.mscenes`) as well as a
tagged Final Draft file. The props, wardrobe, vehicles, background and the rest tagged in
Storyteller go on each scene's sheet, in the category of the same name (a new one when the
schedule has none), with a quantity such as 12 background where Storyteller has one. Import
again after the writers change the script: new tags are added and none is taken off, and a
quantity you set here stays. Each element remembers which Storyteller tag it came from, so
Storyteller's name wins: an element renamed there is renamed here, and one you renamed here
gets Storyteller's name back. Rename it in Storyteller to keep a name.

## Shoot days in a calendar

**File > Export Calendar** writes the shoot days as a calendar file (`.ics`) that any
calendar app imports: one event a day from the call to the wrap, or all day when the day
has no call time, with its scenes and locations. Choose every shoot day, or one cast
member's: their calendar has only their days, at their own call and wrap. Where a location is on the map, the times
are that place's own, so the call shows at the right moment in any time zone. Import a
later export into the same calendar and the days move to their new dates. Save the export
over the last one: a day taken off the schedule, or one a person no longer works, then
comes back as cancelled and leaves the calendar when you import it. Cancelling works only
when the new export replaces the earlier file, same name in the same folder: an export saved
anywhere else has nothing to compare with and cancels nothing. The command line writes the
same file with `method-schedule ics`, and cancels the same way when `--out` names the earlier
file.

Each schedule keeps an id of its own, made the first time it is saved, and the calendar
uses it. Save As makes the copy a schedule of its own, so its export is a new set of days.
A copy made outside the app (in the Finder, say), or written to a new file by the command
line, keeps the same id as the file it came from: to start a separate schedule from it,
open it and use Save As. A calendar exported before the schedule's first save in this
version is replaced once: save the next export over it and the earlier days come back
cancelled as the same days arrive under the new id.

## Keyboard shortcuts

Choose **Help > Keyboard Shortcuts** (`⌘/`) for every command and its keys, with a filter.
The menus show the same keys.

The Help menu also has **What's New** (this version's notes), **Report a Bug** (a new bug
report in your browser, with the version filled in: describe it with an invented schedule,
never a real one) and **Licenses and Notices**.

## Files and backups

- A schedule is one `.mtsc` file. Templates are `.mtst` files and never get written over by
  opening them.
- **Autosave** saves into the file a few seconds after you stop changing it, and when you
  switch away. A schedule never saved gets a recovery copy instead.
- **Recovery copies** cover a crash or a forced quit. The next start offers them under
  Recovered schedules: open one to get your work back, or discard it.
- **Backups**: before a save replaces a file, the version on disk is kept. The last five
  per file are kept. **File > Revert to Backup** brings one back as a single step you can
  undo.
- A file that is locked or read-only is never written over. The app says so and keeps a
  recovery copy; Save As puts your work somewhere else.
- **Pictures**: keep them in the schedule's folder, or a folder inside it. A picture anywhere
  else shows as Missing, so a schedule someone sends you can't open files on your computer.
  **Choose Again** beside its name (for a map, **Plan > Locations > Details > Choose
  Picture**) shows it. You do that once for each picture on each computer.
- **File > Open Recent** lists the last ten schedules.
