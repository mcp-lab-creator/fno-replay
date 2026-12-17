# fno-replay

**Test an options trading idea on past market days, and see what it would really have made after brokerage and taxes, before you risk real money.**

You give it:

1. past NIFTY market data (one file per trading day),
2. your trading rule, for example "when NIFTY goes above 26,000, buy the 26000 call option".

It plays each day back minute by minute, follows your rule exactly, and tells you every trade it made and the profit or loss after all charges.

**What it does**

- Buys NIFTY call and put options by your rule, with an optional stop-loss and target.
- Uses realistic, strict prices: never better than you could really have got.
- Takes off brokerage, STT, exchange fees, SEBI fee, stamp duty and GST, using the rates that applied on that date.
- Tests a rule over many days, and warns you when a good result could just be luck.

**What it does not do**

- It does not trade with real money or connect to your broker.
- It does not sell (write) options.
- It does not include market data. You bring your own.
- It does not give advice. Past results do not promise future profits.

> **Status: early version.** It works, but things may still change. The charge rates are checked against NSE's official circulars but not yet against a real broker contract note, so treat charges as close estimates.

## Contents

- [Part 1: Set up (once, about 15 minutes)](#part-1-set-up-once-about-15-minutes)
- [Part 2: Run your first test](#part-2-run-your-first-test)
- [Part 3: Change the trading rule](#part-3-change-the-trading-rule)
- [Part 4: Use your own market data](#part-4-use-your-own-market-data)
- [Part 5: Test on many days (the honest way)](#part-5-test-on-many-days-the-honest-way)
- [Part 6: Let Claude do it for you](#part-6-let-claude-do-it-for-you)
- [If something goes wrong](#if-something-goes-wrong)
- [Words used here](#words-used-here)
- [How prices and charges are worked out](#how-prices-and-charges-are-worked-out)
- [For programmers](#for-programmers)

---

## Part 1: Set up (once, about 15 minutes)

You only do this part once. You do not need to know how to code.

### Step 1: Open the terminal

The **terminal** is a window where you type commands. You type (or paste) a command, press **Enter**, and wait for it to finish.

- **Mac:** press **Cmd + Space**, type `Terminal`, press **Enter**.
- **Windows:** click **Start**, type `PowerShell`, press **Enter**.

In this guide, every grey box with a command in it is something to paste into the terminal, then press **Enter**.

### Step 2: Install Rust

fno-replay is written in a language called Rust. Installing it is free and safe.

**On a Mac:**

1. Paste this and press **Enter**:

   ```bash
   xcode-select --install
   ```

   A window may pop up. Click **Install** and wait until it finishes. If the terminal says the tools are "already installed", that is fine.

2. Then paste this and press **Enter**:

   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```

   When it asks a question, press **Enter** to pick the normal choice.

**On Windows:**

1. Go to [rustup.rs](https://rustup.rs) and download **rustup-init.exe**.
2. Run it. If it offers to install Visual Studio, choose that option (type `1` and press **Enter**) and let it finish. This can take a while.
3. When it asks how to install Rust, press **Enter** to pick the normal choice.

**Check that it worked:** close the terminal, open a new one (Step 1), and paste:

```bash
cargo --version
```

If you see something like `cargo 1.85.0`, Rust is ready.

### Step 3: Download fno-replay

1. Click this link: **[Download fno-replay (zip file)](https://github.com/mcp-lab-creator/fno-replay/archive/refs/heads/main.zip)**.
2. Find the downloaded file and double-click it to unzip it. You get a folder called **`fno-replay-main`**.
3. Move that folder somewhere easy to find, such as your **Documents** folder.

### Step 4: Point the terminal at the folder

The terminal has to be "inside" the fno-replay folder before you run anything.

1. In the terminal, type `cd` followed by a **space**. Don't press Enter yet.
2. Drag the **`fno-replay-main`** folder from Finder (Mac) or File Explorer (Windows) and drop it onto the terminal window. Its location appears after `cd `.
3. Press **Enter**.

To check, paste `ls` and press **Enter**. You should see names including `README.md`, `Cargo.toml` and `crates`.

> **Remember:** every time you open a new terminal window, do Step 4 again.

---

## Part 2: Run your first test

### Step 5: Run the ready-made example

Paste this and press **Enter**:

```bash
cargo run --example breakout
```

The **first time** takes a few minutes, and you will see many lines starting with `Compiling`. That is normal. Later runs take a second.

At the end you will see:

```text
09:21:00  NIFTY bar 09:20:00 closed at 26004.00 (above 26000.00): buying 75 x NIFTY 2025-11-25 26000 CE with 20% stop-loss, 30% target
09:21:00  bought 75 x NIFTY 2025-11-25 26000 CE at 120.00 (market order filled at the open of the next bar)
15:30:00  sold 75 x NIFTY 2025-11-25 26000 CE at 108.20 (filled at the option's last price of the day)

Profit/loss before charges: -885.00
Charges:                    62.67 (brokerage 40.00, exchange 6.08, SEBI 0.02, STT 8.00, stamp 0.27, GST 8.30)
Profit/loss after charges:  -947.67
Account: 100000.00 -> 99052.33
Largest fall from a high:  3195.00
Fingerprint: 8a6293d31ebb8fc1
```

### Step 6: Understand the result

This replayed one trading day from a sample file. **The prices in the sample are made up**, so it only shows how things work.

- **The rule was:** when NIFTY goes above 26,000, buy 75 units of the 26000 call option, with a 20% stop-loss and a 30% target.
- **At 09:20** NIFTY closed at 26,004, above 26,000. The program only knew this at 09:21, when that minute had ended, so it placed the order then.
- **It bought at ₹120.00**, the price at the start of the next minute. It never uses a price you could not have got.
- **The stop-loss** (sell if the price falls 20%, to ₹96.00) and **the target** (sell if it rises 30%, to ₹156.10) were never reached. So it sold at the end of the day at ₹108.20.
- **Before charges:** (108.20 − 120.00) × 75 = **₹885 loss**.
- **Charges** for the two trades were **₹62.67**: brokerage, taxes and fees. So you would really have lost **₹947.67**.
- **Account:** you started with ₹1,00,000 and ended with ₹99,052.33.
- **Largest fall from a high:** the biggest drop in your account's value at any point in the day.
- **Fingerprint:** a short code for the whole result. The same data and the same rule always give the same code, on any computer. If someone else gets the same code, they got exactly the same result.

---

## Part 3: Change the trading rule

You can change the rule by changing a few numbers in a ready-made file. No coding needed.

### Step 7: Open the rule file

1. Open the `fno-replay-main` folder, then **crates**, then **fno-replay**, then **examples**.
2. Find the file **`strategy_template.rs`**.
3. Open it in a plain text editor:
   - **Mac:** right-click it, choose **Open With**, then **TextEdit**.
   - **Windows:** right-click it, choose **Open with**, then **Notepad**.

> **Mac tip:** in TextEdit, open the **Edit** menu, then **Substitutions**, and untick **Smart Quotes**. Otherwise TextEdit may change quote marks and break the file.

The file looks like a lot of code. You only need to change a few numbers. Use **Cmd + F** (Mac) or **Ctrl + F** (Windows) to find each line below.

### Step 8: Change what you want

Change only the part described. Leave everything else exactly as it is, including brackets, dots and semicolons.

**The NIFTY level that triggers the buy.** Find this line:

```rust
let nifty_crossed_26000 = ctx.crossed_above(&self.nifty, Price::from_rupees(26_000));
```

Change `26_000` to your level, for example `26_050`. (The `_` is only there to make big numbers easier to read. `26050` works too. Never use commas.)

**Buy when NIFTY goes below the level instead of above.** On the same line, change `crossed_above` to `crossed_below`.

**How many units to buy.** Find `OrderRequest::buy(self.option.clone(), 75)` and change `75` to another number. (One NIFTY lot was 75 units in this sample.)

**The stop-loss.** Find `.stop_loss_pct(20)` and change `20` to the percentage fall at which you want to sell. To have no stop-loss, delete that whole line.

**The target.** Find `.target_pct(30)` and change `30` to the percentage rise at which you want to sell. To have no target, delete that whole line. For example, with `.target_pct(10)` the sample day sells at ₹132.00 at 09:25: ₹900 profit before charges, ₹834.58 after.

**Which option to buy.** In the part marked `PART 3`, find:

```rust
let expiry = Date::from_ymd(2025, 11, 25).unwrap();
```

This is the expiry date: year, month, day. A few lines below, `Price::from_rupees(26_000)` is the **strike price**, and `OptionKind::Call` means a call option. Change `Call` to `Put` for a put option. The option you choose must be in your data file. (The sample file only has the 26000 call expiring on 25 November 2025.)

**Your starting money and brokerage.** In the part marked `PART 4`, change `Price::from_rupees(100_000)` (your starting cash) and `brokerage_per_order: Price::from_rupees(20)` (what your broker charges per order).

### Step 9: Save and run it

Save the file (**Cmd + S** or **Ctrl + S**). Then, in the terminal, paste:

```bash
cargo run --example strategy_template
```

With no changes, you see:

```text
Loaded 747 bars for 2 instrument(s) on 2025-11-24
  warning: NIFTY 2025-11-25 26000 CE: 3 bar(s) missing, first at 2025-11-24 13:00:00; gaps are not filled
2025-11-24 09:21:00  order #1 placed: buy 75 x NIFTY 2025-11-25 26000 CE

Trades:
  09:21:00  BUY 75 x NIFTY 2025-11-25 26000 CE at 120.00  (market order filled at the open of the next bar)
  15:30:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 108.20  (filled at the option's last price of the day)

Profit/loss before charges: -885.00
  realised (sold): -885.00   unrealised (still held): 0.00
Charges: 62.67 (brokerage 40.00, exchange 6.08, SEBI 0.02, STT 8.00, stamp 0.27, GST 8.30)
Profit/loss after charges: -947.67
Account: 100000.00 -> 99052.33
Largest fall from a high: 3195.00
Fingerprint: 8a6293d31ebb8fc1
```

The **warning** says the data file has a few missing minutes. The program never fills in missing prices by guessing; it just tells you.

Change one thing, save, run again, and compare. If you see a red **error** instead of a result, you probably deleted or added a character by mistake. Press **Cmd + Z** or **Ctrl + Z** in the editor to undo, save, and try again. The error message gives the line number where the problem is.

> **Careful:** changing numbers until one day looks good does **not** make a good rule. It only fits that one day. Part 5 shows how to test properly.

---

## Part 4: Use your own market data

### Where to get data

fno-replay does not include real market data, because exchanges and data sellers license it. You need **1-minute NIFTY index and NIFTY options data** (open, high, low and close for every minute) from a data vendor. Check that your licence allows you to use it this way.

### What the file must look like

Each file holds **one trading day**. It is a CSV file (a simple spreadsheet saved as text). The first line names the columns:

```text
timestamp,underlying,expiry,strike,option_type,open,high,low,close,volume,oi
2025-11-24 09:15:00,NIFTY,,,,25975.00,25982.35,25973.15,25980.00,,
2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,118.00,118.60,107.55,108.00,150000,4800000
```

- **timestamp:** date and the minute the price bar **starts**, in Indian time. `09:15:00` means the minute from 09:15 to 09:16.
- **underlying:** `NIFTY`.
- **NIFTY index rows** leave `expiry`, `strike` and `option_type` empty (that is why there are several commas in a row).
- **Option rows** fill in the expiry date, the strike, and `CE` (call) or `PE` (put).
- **open, high, low, close:** prices in rupees, like `118.05`.
- **volume** and **oi** (open interest) can be left empty.

You can open the file in Excel or Google Sheets to look at it. If you save it from Excel, choose **CSV** and check that dates still look like `2025-11-24 09:15:00` afterwards. Excel sometimes changes them.

### Run your file

In the terminal, type this, then a **space**, then drag your CSV file onto the terminal window, then press **Enter**:

```bash
cargo run --example strategy_template --
```

Then set the expiry date, strike and Call/Put in `PART 3` of `strategy_template.rs` (Step 8) to an option that is in your file.

**If your file has mistakes**, nothing runs. Instead you get a list of problems with line numbers, for example a price that is not a number or a time outside market hours. Fix those lines and run again.

---

## Part 5: Test on many days (the honest way)

One good day proves nothing. If you keep changing a rule until one day looks good, you have only matched that day's random ups and downs. fno-replay can run the same rule over many days and keeps you honest in three ways.

**1. Practice days and test days.** Your days are split by date. The older days (80% of them) are **practice days**: change your rule as often as you like and look at the results. The newest days (20%) are **test days**. They are locked: your rule is not even run on them. When your rule is finished, unlock them **once**. If the rule did well on practice days but badly on test days, it was only fitted to noise.

**2. Counting attempts.** Each different version of your rule is noted in a small file. The result tells you which attempt you are on, for example "Attempt 7 of 7". Running the same rule again does not count again. A good result after 40 tries means much less than the same result on the first try.

**3. A luck check.** It asks: "If every day's win or loss had been decided by a coin toss, how often would the total be at least this good?" That chance is multiplied by your number of attempts. At 5% or less, the result **passes**. Otherwise it **could easily be luck**. Passing is not proof of a good rule; it only means luck is not the easiest explanation. It needs at least 10 days.

### Step 10: Try it on made-up days

```bash
cargo run --example many_days
```

This runs a rule on 30 made-up days. The rule: after the first 15 minutes, if NIFTY goes above the highest price of those 15 minutes, buy 75 of the call option nearest to NIFTY, with a 20% stop-loss and a 30% target, and sell what is left at the end of the day. You will see:

```text
Practice days: 2026-01-05 to 2026-02-05 (24 days, 20 with trades)
  Won 9, lost 11, flat 4
  Profit/loss after charges: 1929.67 (before charges 3183.75, charges 1254.08)
  Average day: 80.40
  Best day 2026-01-28: 3197.93   Worst day 2026-01-16: -2186.04
  Largest fall from a high, day by day: 6331.47 (low on 2026-01-08)
  Luck check: COULD EASILY BE LUCK
    With random wins and losses, a total this good turns up 41.9% of the time;
    allowing for 1 attempt(s): 41.9% (passes at 5.0% or less)
  Attempt 1 of 1 different version(s) tried on these practice days

Test days: 6 day(s) locked (2026-02-06 to 2026-02-13). Open them once, when the strategy is finished.
```

What this means:

- The rule ran on **24 practice days** and traded on 20 of them.
- It **won on 9 days and lost on 11**. 4 days had no trade.
- In total it made **₹1,929.67 after charges**. Charges alone were ₹1,254.08.
- At its worst, the running total fell **₹6,331.47** below its earlier high. You would have had to sit through that.
- **Luck check:** coin tosses do this well about 4 times in 10. So this is **no evidence** of a good rule, even though the total is a profit.
- **6 test days are locked** and were not used.

### Step 11: Use your own days

1. Make a new folder, for example `my-days`.
2. Put your CSV files in it, **one file per trading day**. The file names don't matter; the date is read from inside each file. You need at least 2 days. For the luck check to give an answer, use at least 13 days (10 practice days and 3 test days); more is better.
3. In the terminal, type this, then a **space**, then drag the folder onto the terminal window, then press **Enter**:

   ```bash
   cargo run --example many_days --
   ```

### Step 12: Change the many-days rule

Open `many_days.rs` (in the same **examples** folder as before) the same way as in Step 7. You can change:

- `.stop_loss_pct(20)` and `.target_pct(30)`: the stop-loss and target, as in Step 8.
- `OrderRequest::buy(call.clone(), 75)`: change `75` to the number of units.
- `if ctx.step() == 15 {`: change `15` to use a different number of opening minutes, for example `30`.

Save and run Step 11 again. The attempt count goes up by one for each new version.

### Step 13: Unlock the test days (only once, at the end)

When you are happy with your rule and will not change it again, run the same command as Step 11, add a **space** and `--open-test-days` at the end, and press **Enter**:

```bash
cargo run --example many_days -- my-days --open-test-days
```

(Here `my-days` stands for your folder; you can drag it in as before.)

Compare the test days with the practice days. If the rule did much worse on the test days, it does not really work. If you change the rule and unlock the test days again, the report warns you that they are no longer a fair test.

> The attempt record is kept in a hidden folder called `.fno-replay` inside `fno-replay-main`. Don't delete it: it is what makes the attempt count honest.

---

## Part 6: Let Claude do it for you

There are two ways to let Claude run fno-replay for you. You can use either or both.

### Way A: Connect Claude to fno-replay (no code at all)

fno-replay comes with a small helper program, an **MCP server**, that lets Claude run tests for you. You describe your idea in plain English; Claude picks the settings, runs the test on your own data and explains the result. It works with **Claude Code** and the **Claude desktop app**.

Claude can use three ready-made kinds of rule:

- **Level cross:** buy when NIFTY goes above (or below) a level, for example 26,000.
- **Opening range breakout:** watch the first minutes of the day (15 by default), then buy a call when NIFTY goes above that range's high, or a put when it goes below its low.
- **Time:** buy at a set time, for example 10:00. It can buy a call and a put together.

Each one can have a quantity, a stop-loss, a target, a time to sell everything (for example 15:00), a fixed strike or the one nearest to NIFTY, and a number of trades per day. Anything held at 15:30 is sold. If your idea doesn't fit these, Claude should tell you; then use Way B.

**Step 14: Install the helper program.** Do Part 1 first. Then, in the terminal, inside the fno-replay folder (Step 4), paste:

```bash
cargo install --locked --path crates/fno-replay-mcp
```

This takes a few minutes the first time.

**Step 15: Connect it to Claude.** The helper may only read the folder you give it, so give it the folder with your data.

- **Claude Code:** in the terminal, type this, then a **space**, then drag your data folder onto the terminal window, then press **Enter**:

  ```bash
  claude mcp add --scope user fno-replay -- fno-replay-mcp
  ```

- **Claude desktop app:**
  1. Find where the helper was installed. On a Mac, paste `which fno-replay-mcp` into the terminal. On Windows, paste `where.exe fno-replay-mcp`. Copy the line it prints.
  2. In the Claude desktop app, open **Settings**, then **Developer**, then **Edit Config**. This opens a file called `claude_desktop_config.json`.
  3. Put this in the file, replacing the two example paths with the line you copied and the location of your data folder, and save it:

     ```json
     {
       "mcpServers": {
         "fno-replay": {
           "command": "/Users/you/.cargo/bin/fno-replay-mcp",
           "args": ["/Users/you/Documents/my-days"]
         }
       }
     }
     ```

     On Windows, the paths look like `C:\\Users\\you\\.cargo\\bin\\fno-replay-mcp.exe`, with every `\` written twice.
  4. Quit the Claude desktop app completely and open it again.

**Step 16: Ask Claude.** For example:

> Check my data folder, then test this on all my days: after the first 15 minutes, buy the call nearest to NIFTY when NIFTY goes above the opening high. 75 units, 20% stop-loss, 30% target.

Claude checks the data, says the rule back to you in plain words, runs it and explains the result, including the attempt number and the luck check. It will not unlock your test days unless you tell it the rule is finished.

### Way B: Let Claude write the code (any rule)

If you have [Claude Code](https://claude.com/claude-code), it can also write a new rule as code, so you are not limited to the three kinds above. This project includes instructions that teach Claude how.

1. Open the `fno-replay-main` folder in Claude Code.
2. Describe your rule in plain English, for example:

   > Buy the 26000 call when NIFTY crosses above 26,000, with a 20% stop-loss and a 30% target. What would it have made on the sample day?

Claude writes the rule, runs it and explains each trade, the charges and the profit or loss.

**About your data:** with either way, your data files stay on your computer, but what Claude reads (results, and for Way B anything it opens) is sent to Claude. The helper in Way A sends only results and summaries, never your raw price rows. Check your data licence first.

Claude Code and the desktop app need a paid Claude plan.

---

## If something goes wrong

- **`cargo: command not found`** (Mac) or **`cargo is not recognized`** (Windows): close the terminal and open a new one. If it still happens, install Rust again (Step 2).
- **`could not find Cargo.toml`** or **`no example target named ...`**: the terminal is not inside the fno-replay folder. Do Step 4 again.
- **`linker 'cc' not found`** or **`xcrun: error`** (Mac): run `xcode-select --install`, wait for it to finish, and try again.
- **`link.exe not found`** (Windows): Visual Studio's C++ tools are missing. Run rustup-init.exe again and choose the Visual Studio option.
- **A red `error` after you edited a file:** undo your last change (**Cmd + Z** / **Ctrl + Z**), save and try again. The message shows the line number with the problem.
- **`order refused: no closed bar for this instrument yet`:** the option you chose is not in your data file, or has not traded yet that day. Check the expiry date, strike and Call/Put in `PART 3`.
- **`Could not load ...`** followed by a list: your data file has mistakes. Each line of the list says which line of the file is wrong and why.
- **`the test days would leave no practice days`:** your folder has only one day. Add more days (see Step 11).
- **`Charges: not included`:** your data is from before 1 April 2023. fno-replay has no charge rates for those dates, so it shows the result **before charges** instead of guessing.
- **Claude doesn't show the fno-replay tools:** in Claude Code, run `claude mcp list` and check that `fno-replay` is there. In the desktop app, check the paths in `claude_desktop_config.json`, then quit and reopen the app.
- **`is outside the folders this server may read`:** the helper may only read the folder you gave it in Step 15. Connect it again with the right folder.
- **The first run is slow:** that is normal. Rust builds everything once; later runs are fast.

---

## Words used here

- **NIFTY:** the NIFTY 50 index of the National Stock Exchange of India.
- **Option:** a contract you can buy. A **call (CE)** gains when NIFTY rises; a **put (PE)** gains when NIFTY falls.
- **Strike:** the NIFTY level an option is based on, for example 26000.
- **Expiry:** the date the option ends.
- **Premium:** the price of one unit of an option, for example ₹120.00.
- **Lot / units:** options are traded in fixed group sizes called lots. The sample uses 75 units.
- **Bar:** the open, high, low and close price for one minute.
- **Stop-loss:** sell automatically if the price falls by this much, to limit the loss.
- **Target:** sell automatically if the price rises by this much, to take the profit.
- **Slippage:** paying a little more, or getting a little less, than the price you expected.
- **Charges:** brokerage, STT, exchange fee, SEBI fee, stamp duty and GST.
- **STT:** securities transaction tax, paid when you sell.
- **Drawdown ("largest fall from a high"):** the biggest drop from a high point. It shows how bad things got along the way.

---

## How prices and charges are worked out

### How trades get their price

These rules are strict on purpose, so results are never better than real life.

- **A buy or sell happens at the opening price of the next minute**, never at the price the rule just saw.
- **Stop-loss and target** are worked out from the price you actually paid. A 20% stop-loss on ₹120.05 is ₹96.00 (rounded down to a valid price); a 30% target is ₹156.10 (rounded up).
- **If the price jumps past your stop-loss** between minutes, you sell at that worse price, not at the stop-loss.
- **If the stop-loss and the target are both reached in the same minute**, nobody can know which came first, so it assumes the stop-loss (the worse one).
- **If an option doesn't trade for 5 minutes** after your order, the order is cancelled. An old price is never used.
- **You can't spend more cash than you have** (₹1,00,000 by default, including charges already owed), and you can only sell what you hold.
- **At 15:30**, anything you sell fills at the option's last price of the day. Anything still held is valued at that price.
- **Slippage** is off by default. You can turn it on in `PART 4` of `strategy_template.rs` (`slippage_ticks`; each tick is ₹0.05 against you per trade).

Every trade records which of these rules set its price. The full rules are in [`book.rs`](crates/fno-replay/src/book.rs).

### Charges

Charges are worked out on the premium (price × quantity):

- **Brokerage:** ₹20 per executed order by default. Change it to what your broker charges (Step 8).
- **STT:** on sells only. 0.1% until 31 March 2026, 0.15% from 1 April 2026.
- **Exchange transaction charge:** on buys and sells. 0.03553% (₹3,553 per crore) since 1 October 2024, including NSE's investor-protection contribution.
- **SEBI fee:** ₹10 per crore, on buys and sells.
- **Stamp duty:** 0.003%, on buys only.
- **GST:** 18% of brokerage + exchange charge + SEBI fee.

The engine uses the rates that applied on your data's date, back to 1 April 2023. For older dates it says charges are not included rather than guess. STT is rounded to the nearest rupee for the whole day, as on a contract note; everything else to the nearest paisa. Options held until expiry are not settled, so STT on exercise isn't charged.

**Where the rates come from:** the current exchange charge and STT are checked against NSE's own circulars (NSE/FA/73061 and NSE/FATAX/73524). Before October 2024, NSE charged brokers by volume slab, so for those dates the engine uses the rate brokers commonly passed on. **The rates have not yet been checked against a real contract note.** If your broker's figures differ, you can use your own (see [For programmers](#for-programmers)). The full rate table and its sources are in [`charges.rs`](crates/fno-replay/src/charges.rs).

---

## For programmers

fno-replay is a Rust library. The examples above are small programs built on it. Library docs: [`lib.rs`](crates/fno-replay/src/lib.rs); CSV format details: [`data.rs`](crates/fno-replay/src/data.rs); many-day runs: [`study.rs`](crates/fno-replay/src/study.rs).

**Use it from your own project:**

```bash
cargo new my-strategy
cd my-strategy
cargo add fno-replay --git https://github.com/mcp-lab-creator/fno-replay
curl -o day.csv https://raw.githubusercontent.com/mcp-lab-creator/fno-replay/main/crates/fno-replay/examples/data/synthetic-2025-11-24.csv
```

Copy [`strategy_template.rs`](crates/fno-replay/examples/strategy_template.rs) into `src/main.rs` and run `cargo run -- day.csv`. You get the same result as in Step 9.

**A strategy** implements the `Strategy` trait. `on_bar` runs once per minute after that minute's bars close (375 times, 09:16 to 15:30) and sees only closed bars through `Context`; `on_session_end` runs once at the close. Orders are placed with `ctx.submit(OrderRequest::buy(option, qty).stop_loss_pct(20).target_pct(30))`.

**JSON output** for other programs and AI tools: `cargo run --example breakout -- --json`, `cargo run --example many_days -- --json`, or `result.to_json()` / `report.to_json()` in code. Money values are exact strings in rupees.

**MCP server:** [`crates/fno-replay-mcp`](crates/fno-replay-mcp) is a stdio MCP server built on the official Rust SDK ([`rmcp`](https://crates.io/crates/rmcp)). Tools: `check_data`, `run_day` and `run_days`. Rules come from a fixed menu ([`rules.rs`](crates/fno-replay-mcp/src/rules.rs)), not a strategy language. The server reads only inside the folders it is started with (default: the current folder), writes only `.fno-replay/attempts.txt` inside a data folder passed to `run_days`, and returns results and summaries, never raw price rows. Run `fno-replay-mcp --help`.

**Your own charge rates:**

```rust
use fno_replay::{ChargeModel, ChargeRates, Date, Price, ReplayConfig};

let config = ReplayConfig {
    charges: ChargeModel::Custom {
        rates: ChargeRates {
            effective_from: Date::from_ymd(2026, 4, 1).unwrap(),
            exchange_ppb: 355_300, // 0.03553% written as parts per billion
            sebi_ppb: 1_000,       // ₹10 per crore
            stt_sell_ppb: 1_500_000, // 0.15%
            stamp_buy_ppb: 30_000, // 0.003%
            gst_percent: 18,
        },
        brokerage_per_order: Price::from_rupees(20),
    },
    ..ReplayConfig::default()
};
// Then: Replay::with_config(data, config).run(&mut strategy)
```

Use `charges: ChargeModel::None` to turn charges off.

**Many days in code:**

```rust
let study = Study::load_dir("my-days", SessionConfig::default())?
    .attempt_record(".fno-replay/attempts.txt");
let report = study.run(|_date| MyStrategy::default())?;
println!("{report}");
```

Options: `.config(replay_config)`, `.holdout(Holdout::LastPercent(20))` (also `LastDays(n)`, `From(date)`, `None`) and `.open_test_days()`. Each day starts with fresh cash and a fresh strategy; nothing is carried overnight.

### Guarantees

- **No look-ahead.** A strategy only sees bars that have closed. This is tested: replacing every bar after time T with random data must not change any decision made before T.
- **Deterministic.** The same inputs give byte-identical results on every run and every machine. Prices and money are integers (ticks and paise), never floating point.
- **Nothing hidden.** Every fill records why it happened, which fill rule set its price, and its charges.

### Roadmap

**Phase 1: core replay engine**
- [x] Read NIFTY index and options OHLC data from CSV
- [x] Validate timestamps, prices and instruments
- [x] Replay a session in strict time order
- [x] Rust `Strategy` trait
- [x] Prevent future-data leakage (with tests)
- [x] Deterministic results (with tests)

**Phase 2: fills, positions and reports**
- [x] Orders fill at the next bar's open, with optional slippage
- [x] Stop-loss and target, with pessimistic same-bar and gap rules
- [x] Cancel orders for options that stop trading (no stale prices)
- [x] Cash, positions, profit/loss (realised and unrealised) and largest drawdown
- [x] Every fill records why it happened
- [x] JSON report for other programs and AI tools

**Phase 3: charges**
- [x] Brokerage, STT, exchange charge, SEBI fee, stamp duty and GST on every trade
- [x] Rates chosen by date (from April 2023), including the October 2024 and April 2026 changes
- [x] Contract-note rounding; profit/loss before and after charges
- [x] Your own rates and brokerage, or charges off
- [ ] Checked against real contract notes

**Phase 4: many days, honestly**
- [x] Run one strategy over a folder of days, with totals, best and worst day, and drawdown across days
- [x] Locked test days the strategy is not tuned on
- [x] A count of how many versions were tried
- [x] A luck check that allows for the number of attempts
- [ ] Contract details by date (lot sizes, expiries, holidays)

**Phase 5: MCP server**
- [x] Local MCP server for Claude Code, the Claude desktop app and other MCP clients
- [x] Tools to check data, run one day and run many days
- [x] Built-in rules: level cross, opening range breakout and time entry, with stop-loss, target, exit time and strike choice
- [x] Reads only the folders it is given; returns results, never raw price rows

**Out of scope for v1:** option selling and margin (SPAN), live data, broker connectivity, a strategy language, any UI.

## Data

No market data is included, and none will be. Market data is licensed by exchanges and vendors. Use your own CSV files. The repo ships small **made-up** data files for tests and examples only.

## Disclaimer

For education and research only. Not investment advice. Simulated results are estimates and do not guarantee future returns. Not affiliated with NSE, BSE, SEBI or any broker.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
