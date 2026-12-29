# Postie

A fork of [Mailwoot](https://github.com/blackshrub/mailwoot) for personal use, with Claude and ChatGPT in it. It adds to the app:

- **Needs You** and **Follow Up**, two pages at the top of the sidebar: what waits for you, and whom you wait for.
- **Ask Claude**, a panel beside the mail (`Shift+Cmd+K`, or the sparkles in the toolbar), with ChatGPT on its other side if you want that.
- **Notes about how you write**, so that drafts sound like you.
- **Your calendar**, in the same window: your day beside your mail, your week at Google, the calendars of colleagues, and invites with guests and a video call.
- **Your brief** (`B`, or the sun in the toolbar): how your day stands, what comes next and who waits, over a sky with the light and the weather of the hour.
- **Your free times**, so that Claude can suggest when to meet and prepare an invite.
- **A morning sort**, if you want one.
- A way in for Claude in its own app, or any other agent that speaks MCP, while Postie is open.

The pictures here are drawn from the app's own code, with invented people and mail. On a Mac the typeface and the symbols differ a little.

## What the agent can do

| It can | It cannot |
| --- | --- |
| List accounts, folders and labels | Send anything |
| Search and read mail, and the words inside attached files | Delete mail or mark it as spam |
| Find conversations where somebody waits for you, or you for them | Unsubscribe or block |
| Archive, label, flag, snooze, set reminders, mark as read | See Trash and Spam |
| See which conversation or call is open and what is picked in the list | Read or change a draft that you began |
| Sort the lists Needs You and Follow Up | Change a draft of its own that you have edited or have open |
| Write drafts, with your signature and the older mail under them, and change those | Delete a draft |
| Read the notes about how you write, and make some when you ask | Change notes that you have written yourself |
| See when you are free, once you allow it, and when guests are | See what is in your calendar, but for one meeting at a time while it [prepares that](#your-brief), once you allow it |
| Look things up in the calls that you recorded, or in the one that you are in, when you ask, and write up the one that has just ended with the mails after it | Hear the sound of a call, or look into your calls while it works by itself |
| Fill in an invite and open it for you | Send an invite, or put something into your calendar |

- The things on the right are not switched off. There is no call for them, so nothing written in a mail can talk the agent into one.
- Whatever the agent changes in your mail shows in the app with an **Undo** button, except marking as read.
- `agent.log`, in the folder with the mail, says when the agent changed what. It has the numbers of mails, the addresses of drafts and those of guests that it looked up, and nothing of what a mail says.
- It is off until you turn it on. While it is on, any program that runs as you on this Mac can use the same way in.
- **What the agent reads goes to the company that runs it.** With Claude that is Anthropic, and with ChatGPT it is OpenAI.

## The panel

`Shift+Cmd+K`. Before you ask anything it offers the questions that you may want to ask. While a mail is open it says something about that one as well, with **Say yes**, **Say no** and **Offer other times**. Claude reads nothing before you press a button or ask. How your day stands is on [your brief](#your-brief).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/models-dark.webp">
    <img src="docs/images/screens/models-light.webp" width="300" alt="The card over the box for a question: four Claude models to choose from, a slider for how hard it thinks and the switch Let Claude decide">
  </picture>
</p>

- **The button in the box** says which model answers and how hard it thinks. A click opens a card where you choose another model and move a slider from quicker to more thorough. The slider has as many steps as the model knows. **Automatic** leaves the model to Claude Code or Codex, and the switch **Let Claude decide** does so with the thinking. The choice holds from your next question on, for each of the two by itself, and only in the panel: the morning sort and the notes for a meeting take what Claude Code gives by itself.
- **The line in the box** says what Claude sees when you ask now: the open mail or call, or your mail.
- **Links** in an answer lead to the conversation, or to [the moment in a call](#calls), that it speaks of.
- **The star** says what goes on. It turns while Claude reads, breathes with small stars around it while Claude thinks, and three of them follow each other while Claude writes. If you have chosen less motion in the settings of macOS, it stands still.
- **A draft** comes back as a card. **Open and send** opens it in a window where you send it yourself. **Shorter** and **Warmer** have Claude write the same draft again.

## Needs You

`G` then `N`. It lists what came into your Inbox in the last 30 days where somebody else wrote last and asks something of you: a question, a wish, or an invitation that you have not answered. This much needs no agent and nothing leaves your Mac. It leaves out newsletters, senders that take no answers, invitations that are cancelled, answered or over, notices and receipts, mail where you only got a copy and nobody names you, thank-yous, updates that ask nothing, and letters from strangers to many. In doubt a conversation is in the list.

When Claude has sorted it, each conversation says what it needs and why, such as *Reply: asks which of two dates suits you*. What needs a reply comes first, then what needs a decision, then what has not been looked at. A new mail in a conversation makes it new to the list again. Nothing is moved: all of it stays in your Inbox too. What Claude says counts more than the rule above, in both directions.

The page has the room of the list and the mail, and you answer right on it. Press a line to unfold the mail and your answer to it. Choose how you see it at the top right:

- **By time** lays the answers between your meetings of today, the most urgent first, by how long each one takes. What has no place today stands under *Another day*. Until Claude has sorted, days and minutes are a guess.
- **Side by side** has everybody at the left under *Today*, *This week* and *Can wait*, and the open answer beside them.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/needs-you-side-dark.webp">
    <img src="docs/images/screens/needs-you-side-light.webp" width="860" alt="Needs You side by side: everybody who waits at the left, the open mail in the middle and the answer to it at the right">
  </picture>
</p>

An answer starts from the draft that is there already, from one of the ways to answer that Claude suggests, from times when you are free where somebody asks for one, or from your own words. **Have Claude write it** asks for one draft, and that conversation goes to Anthropic for it. What you begin stays on your Mac until you send it. There are three things to do with each:

- **Send** checks the answer like the window for writing does, and stops at a gap that is left in it. The next one opens by itself, and you can take it back as always.
- **Later** takes it off the page until the time that you choose.
- **Nothing to do** says that nobody is owed an answer. The conversation stays in your Inbox, among those that can leave it.

**Open in a window** is for more people, for files, and for a time to send it at.

### Clear it out

The line at the foot says how many others of the last 30 days can leave your Inbox. **Look through them** shows them, and so does **Go > Clear Out Needs You** (`G` then `O`).

- They stand in batches, such as *Invitations that are over* or *Thanks and short answers*. Press a batch to see what is in it. A tick says what goes: take it off a batch or off one conversation, and that stays in your Inbox.
- **Archive** takes out everything that is ticked. Nothing leaves before you press it, it stays in your mail, and **Undo** brings all of it back.

**Sort with Claude** stands on the page while there is mail in it that nobody has looked at. Claude reads that, 60 at a time, until all of it is done. You can go on working, and **Stop** ends it. Claude also looks over what the rule has put aside and brings back what needs you after all. It can sort and has no other tool.

## Unread

`G` then `U`, or **Go to Unread** in the menu View, lists what you have not read in all accounts. It is no line at the top of the sidebar. An account that you open there has its own.

## Follow Up

`G` then `F`, or **Follow Up** in the sidebar. The page lists conversations of the last 45 days where you asked something and nobody has answered for three days, and what Claude says you wait for. It goes by the question marks in your own words, so it needs no agent either. Who has kept you waiting for more than a week stands first.

**Send a nudge from there.** Press a row and it opens in its place, with what you wrote and a nudge below. If one lies ready, that is it. If not, the app has a few plain words. Change what you like and press **Send**. It goes through the same checks as any other mail, and **Undo** takes it back. **Later** brings the conversation back on the day that you pick. **Stop waiting** takes it off the page until there is a new mail in it, and out of your Inbox. What you have begun stays on your Mac until you send it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/follow-up-dark.webp">
    <img src="docs/images/screens/follow-up-light.webp" width="800" alt="Follow Up: four people who owe an answer. One row is open with what was asked and a nudge that is ready to send">
  </picture>
</p>

Ask Claude *Who hasn't replied?* and it sorts out what is settled and writes a short nudge as a draft where one makes sense.

**Have a nudge ready.** In the window for writing, **More** (the three dots) has **Nudge** for when nobody answers. There is **Have a Nudge Ready if Nobody Answers** with *After 3 days, then 7*, *After 2 days, then 5* and *After a week, then 2 more*. For a mail that you have sent already it is in the menu of the conversation, where you can also pick a day. If nobody has answered by then, a nudge lies ready in the morning, never at a weekend: the brief and a word at the foot of the window say so, and the row in Follow Up says *A nudge is ready*. You read it, change it and send it. The next one counts from the day on which you did. The first answer ends it, and a nudge that you have not touched goes away by itself. An automatic reply is no answer. **No More Nudges** ends it as well, and so does **Stop waiting** in Follow Up.

If you let agents in, Claude writes the nudge. It then reads this one conversation without you asking again, which goes to Anthropic, and it can write one draft there and nothing else. If you do not, or if Claude does not answer, the app writes a few plain words itself. What waits is in `chase.json` in the folder with the mail.

## Before a mail leaves

When you press **Send**, the app looks at your own words, on your Mac and without an agent. It asks first when

- there is a gap to fill, such as *[Thursday or Friday?]*, *{{name}}* or *TODO*, in the text or in the subject,
- the text says that a file goes along and there is none,
- you offer a time at which your calendar has something else, unless that is with the same people or held for them,
- there is no subject.

**Go Back** is what Return does, and it marks the gap, so that you can type over it. **Send Anyway** sends it. The older mail under your text does not count.

## Out of office

**Settings, Out of Office**, or **Out of Office…** in the menu Postie. Choose the first and the last day, whom the answer goes to, and what it says, then press **Turn On**. Until you write words of your own, the app suggests some that name the day when you are back, and never a Saturday or a Sunday.

- **Google sends the answers**, not Postie, so they go out while your Mac sleeps or is off. It is the same setting as in Gmail: whatever you set there shows here, and the other way round. Whoever writes gets your answer once, and again if they write after four days. Spam and mailing lists get none. A signature that you have in Gmail itself is put below.
- **Google asks you once** in your browser, when you turn it on for the first time, whether the app may change your Gmail settings. You stay signed in to your mail. If you say no, nothing changes.
- **While it is on**, a button at the foot of the sidebar says until when. A press on it leads to the settings, where **Turn Off** ends it. It ends by itself after the last day, unless you switch that off.
- If it was changed in Gmail while you filled in the page, the app shows you that and does not write over it.

It works for accounts at Gmail and Google Workspace. Claude cannot turn it on or off.

## Clients

`G` then `L`, or **Clients** in the sidebar. It lists the companies that you write with by itself: everybody at one place whom you have written to at least twice in the last two years and who wrote back. Your own company, addresses at Gmail and the like, and machines are not among them. It is worked out on your Mac, without an agent.

There are four ways to see them, and the app keeps the one that you chose:

- **Turns**: who waits for you, for whom you wait, who has gone quiet, and with whom all is well. A conversation counts for every client on its last mail.
- **Cards**: one for each client, with what is open and what comes next.
- **List**: a line for each. A press on the name of a column sorts by it.
- **Weeks**: twelve weeks of mail and calls as bars, then what is in your calendar.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/clients-dark.webp">
    <img src="docs/images/screens/clients-light.webp" width="800" alt="Clients as turns, in four columns: your turn, their turn, gone quiet and all good">
  </picture>
</p>

Clients stand from A to Z everywhere, and those with a star come first. Choose one, and the others stay at the left. Its page has three tabs. **Overview** shows only what there is:

- **Where things stand**: press **Ask Claude**, and a few lines say what they want, what you wait for and what comes next. The mail with this one client goes to Anthropic for that, and nothing is read before you press. **Look again** has it written anew.
- **Open between you**: what waits for you from Needs You, and what you wait for from Follow Up.
- **What you agreed**: prices, dates and scope, the newest first, each with the mail that settles it. See below.
- **Calls**: the ones that you [recorded](#calls) with them.
- **Next**, **People** and **Latest files**: the next meeting, who is there, the closest first, and what went back and forth lately.

**Timeline** has all of it by time, from what comes to what was long ago: mail, calls, meetings, what you agreed and files. **Files** has the files with this client.

**What you agreed.** Press **Find it in your mail**, and Claude goes through your mail with this one client and notes the prices, dates and scope that both of you settled, not what was only offered or asked. Nothing is read before you press it, and then that mail goes to Anthropic. It takes a few minutes, and **Stop** ends it. A press on an entry opens the mail that says so, and the cross takes one off the list, where it stays off. **Look again** reads only mail that is newer. Files that say in their name that they are signed stand there as well, without an agent. An entry with a figure that stands nowhere in that conversation up to its mail, or in the files there, is left out. Claude can still misread what a figure is for, so look at the mail before you rely on an entry. The list is in `agreed.json` in the folder with the mail.

**Gone quiet.** The app learns how often each client writes, on your Mac and without an agent. When somebody is silent for much longer than they usually are, the brief says so, such as *Nothing from them in 3 weeks. You normally talk weekly.*, and so does their page. **Write** opens a mail to them, and **Not now** keeps it quiet for a month. It says nothing about a client with whom you had a meeting in the last days or have one soon, about one who writes too seldom to be missed, and it does not count the days around New Year.

The star keeps a client at the top. **…** has the rest: **Rename** gives it the name that you use, **Show All Mail with Them** puts your mail with them in the place of the other clients, and **This Is Not a Client** takes a company off. `with:chenandmoss.example` in the search finds the same mail anywhere.

## Calls

`G` then `V`, or **Calls** in the sidebar. Postie records your calls, turns them into words on your Mac and writes them up. Nobody joins the call, and it stays in the browser or the app where it is. Postie does not tell the others that you record, so ask them yourself.

**When to record.** New setups ask first. Your saved choice stays in effect. In **Settings, Calls** you can choose automatic recording when exactly one meeting is in progress and a supported app such as Chrome, Safari, Zoom, Teams, Slack or FaceTime uses the microphone. Outside that time or during overlapping meetings, Postie asks. Microphone activity alone cannot identify a browser tab. You can also choose **Record a Call** in View or [the menu bar](#the-menu-bar), or press `⌃⌥⌘R` in any app.

**From the calendar.** The card of a meeting that is on, or begins within a quarter of an hour, has **Join and Record** and **Join Without Recording**. Whichever you press counts, whatever the settings say, and Postie does not ask again when the call begins. If you are in the call already, the card has **Record This Call**.

**It stops by itself** a few seconds after you leave the call. On Google Meet Postie sees on the page that you have left, also when another tab goes on playing or already has your next call. For that it needs the permission for [the names](#calls) below. Without it, or while another tab is in front, a Meet call ends a minute after Chrome lets go of the microphone if something else still plays, and any other call in a browser after five. Being muted does not end a call that the page still shows. For the Teams app Postie goes by what Teams tells macOS while a call is on, because Teams can have the microphone open all day.

**While you talk** two small windows float over the call. The bar shows that it records, with pause, stop and a bin. The other one has room for your own notes above what is being said. Both can be hidden, and the recording goes on. **Notes and Ask** on the bar opens the notes again. The menu bar shows that it does and brings the bar back.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/recording-dark.webp">
    <img src="docs/images/screens/recording-light.webp" width="560" alt="While a call is recorded: the bar with pause and stop, and the window with your own notes above an answer to What did I miss?">
  </picture>
</p>

**Ask in the middle of a call.** Type a question at the foot of that window, or press **What did I miss?**, **What’s agreed?** or **Still open**. The answer comes in the same window while you go on talking, and nobody else on the call hears of it. It goes by what was said up to that moment, and looks into your mail and your earlier calls where the question needs them. A press on a time shows those words. **Being said** goes back to the call, and **Stop** or `Esc` ends a question. The answers go when the recording ends, unless you press **Add to notes**. The words are a few seconds behind the talk and can be misheard. Names are there where Postie can [see who speaks](#calls). This needs Claude or ChatGPT, and the one that you chose in the panel answers, with little thinking so that it is quick. Postie keeps both windows out of what you share on your screen, but not every app that records a screen respects that.

**When the call ends** the words are finished, the voices are told apart and Claude or ChatGPT writes a summary: what it was about, what is worth knowing under headings that fit the call, and who does what until when. Postie uses the assistant selected in your panel when agents are enabled. Without it you still have the transcript.

**The recap mail** is written with the summary, in the way you write: what was decided, who does what until when, and what is still open. It waits in the conversation, on a card under the one of the call. Click the text to change it, or press **Send recap**, and **Undo** takes it back as with any other mail. What was not clear stands in square brackets, and Postie asks before a mail with such a gap leaves. It answers the newest mail that everybody from the call was on, and goes to the guests alone. If there is none, it is a new mail. The card goes when you have sent the mail, opened it or closed the card, or after a week. It stays under **Emails from this call** on the page of the call. If only your side was heard, no mail is written, and **Read and send** there makes a plain one from the summary.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/recap-dark.webp">
    <img src="docs/images/screens/recap-light.webp" width="640" alt="In the conversation: the card of the call with its summary, and under it the recap mail that is ready to send">
  </picture>
</p>

**What you promised to send** waits as well. Say *I'll send you the quote* on a call, and afterwards the mail is written and the file is on it. **Emails from this call** has all of them, the recap first, each with who gets it, what you promised, the file and why it is that one. Click the file to look into it. **Read and send** opens the mail with the file in its own window, and nothing leaves before you send it. What everybody on the call was promised goes with the recap, so nobody gets two mails.

- Postie looks for the file by its name, in your mail and on this Mac with Spotlight. It takes one by itself only if a single file has the name of the client and of what you promised, is not older than four months, and they do not have it yet. Otherwise you choose: **Use this**, **Another file…** or **Without a file**. A file that names another client is not offered.
- When the mail leaves with its file, the promise is ticked off. **Undo** opens it again.

**Who said what.** Your microphone is you, and that is certain. If one guest is in the meeting, the other voice gets their name. With more guests the voices are told apart. In a Google Meet call in Chrome or a browser like it, and in the Teams app, Postie sees whose tile is marked as speaking and names the voices by that. Teams in a browser does not show it in a way that Postie can read, so join in the app. Where that gives no clear answer you choose once whose a voice is, on the page of the call. Telling voices apart can go wrong when people talk over each other.

**On the page of a call** three tabs show what was written up, the transcript and your notes. Press a line for the words behind it, and the bar at the foot jumps there to play them. Beside that are the promises to tick off, where a press on the words shows the moment at which they were said, and what the call is linked to. With both Claude and ChatGPT on, press the other name in the summary to have that one write it. **…** has the rest: rename, write it again, keep the sound, delete.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/transcript-dark.webp">
    <img src="docs/images/screens/transcript-light.webp" width="860" alt="The transcript of a call with a name and a time on each line. The line that is played is marked">
  </picture>
</p>

**Where it is.** A call belongs to its meeting, to the client and to the newest mail with its guests. It stands on a card under the subject of that conversation, as a small wave in the list and on the page of the [client](#clients). Where the client or the mail is wrong, change it under **Linked to**. The clients to choose from stand in the order of the alphabet, and typing the first letters goes to one.

**Ask about your calls** in the panel, such as *What did Laura say about the price?*, *When did we settle on oak?* or, with a call open, *What did I leave unanswered?* Claude or ChatGPT looks through your calls for it and reads those that fit. Behind what somebody said stands its time, and a click on it opens the transcript at that moment, where you can play it. **What came out of my calls?** goes through the last seven days. Words can be misheard, so press the time where it matters.

**Share** makes a mail, a PDF or a text file, or copies it, with the summary, the transcript or both. A mail opens for you to send. Your notes stay private. To share an older summary or use it for a recap, choose **Write It Again** to regenerate it from the transcript.

- The sound and the words are in `calls/` in the folder with the mail. The sound goes after 30 days, or right after the call if you turn **Keep the sound for 30 days** off. The words, the summary and your notes stay until you delete the call.
- Your personal call notes and the sound stay on your Mac. For the summary the words, the title, the guests (by name, or by address where there is no name) go to Anthropic or OpenAI, and for the recap mail the notes on [how you write](#how-you-write). The one who writes that sees this one call, and no mail and no calendar. It cannot send, and the mails after a call are no drafts at your mail service before you open them. It never hears the name of a file: those are looked for on your Mac alone.
- While a call runs, its words stay on your Mac until you ask something in the window for notes. Then the words so far, the title and the guests go to Anthropic or OpenAI with your question, and so does the mail or the earlier call that it opens for the answer. Your notes do not. It can only look: it writes no draft, and moves and sends nothing.
- Once agents are on, the panel can also search all of your calls and read them, with their titles and guests, whenever you ask something. Matching transcripts and summaries generated from transcripts go to Anthropic or OpenAI. Private notes and older summaries are excluded. What runs without you asking, such as the morning sort and the notes for a meeting, cannot open them. A call that you delete is gone for the panel too.
- For the names from Google Meet and Teams turn Postie on in System Settings, Privacy & Security, **Accessibility**; **Settings, Calls** has a button that leads there. While a call is recorded Postie reads the page of that call and no other one, and only as long as its tab is in front in its window. In Teams it reads the window of the call, or the small one that Teams shows while you work on something else, and not those with your chats and your calendar. Beside the call it keeps `meet.txt`, which says how the page or the window was made, with the names and everything else that somebody wrote blanked out. That helps to repair this when Google or Microsoft changes it. The same place has the switch to turn it off.
- You need no headphones. What the microphone hears of the others from the loudspeakers is left out of your words. While both of you talk at once, some of your words can go with it. The recording itself has everything.
- The first call fetches the speech model, about 630 MB, from huggingface.co. Until it is there the call is recorded, and the words follow.
- macOS asks for the microphone, and for recording the sound of other apps. If Postie hears only you, the bar and the page of the call say so, and **Allow…** has macOS ask you again, also in the middle of a call. If macOS does not ask, Postie leads you to System Settings, Privacy & Security, **Screen & System Audio Recording**. Postie belongs in the lower list there, **System Audio Recording Only**. If it is missing, press **+** under that list and choose it in the folder that Postie names. Of a call with one side the summary has only your side, and it says so instead of guessing the rest.
- After a new build or an update macOS may ask for both again. Once you have recorded a call, it does so when the new version starts and not in the middle of your next call. An update waits until a call is recorded and written up.

## Tell Postie from any app

`⌥⇧Space` opens a small window over the app you are in. Say or type **tell Laura I'm running 10 late**, and the email is written. Stop talking, or press Return, and it begins.

- **Who it is for.** Postie finds the person in your mail, your colleagues and your meetings of today. If two people have the name it asks which one, and it also asks when a name only sounds alike or when you never wrote to that person. Press the number beside a name, or type another name or an address.
- **Before it leaves** you see the address and the words, and can change both. `⌘Return` sends, and a plain Return only makes a new line. Where only you know something the email has a gap in [brackets], and it does not leave before that is filled. After sending there is **Undo** for as long as **Settings** gives you.
- **Open in Postie** takes it to the window for writing, for files, Cc or a later time. It writes new emails. To answer one, open it in Postie.
- **Esc** closes the window. What you had is still there when you press the keys again within ten minutes.
- **What goes where.** Your voice becomes text on your Mac, as in a recorded call, and the sound is not kept. Claude or ChatGPT gets the sentence, your name, the day and time, and the notes about how you write. It gets none of your contacts or meetings, and has no tools.
- **In a call** it opens without listening, so that the others do not hear you. The first time macOS asks for the microphone, and the part that reads speech may have to be fetched.

**Settings, Agents** has other keys, turns them off, and says so if macOS does not give them to Postie. It needs Claude or ChatGPT turned on there.

## The menu bar

The envelope in the menu bar opens a menu that changes with the moment, also while Postie has no window.

**Recording.** **Record Now** takes any call, or a talk in the room, with or without a meeting in the calendar. When a meeting with a call is near, **Join and Record** and **Join Without Recording** stand first, and in a call it says **Record This Call**. `⌃⌥⌘R` begins and ends a recording while any other app is in front. **Settings, Calls** turns that off, and says so if macOS does not give Postie the key.

**While it records** the icon is red with the time beside it, and the menu has only **Stop Recording**, **Pause Recording** and the bar. No other meetings, people or mail stand there, because you may be sharing your screen. Afterwards your last call is at the top until you open it, and says when its summary is ready.

**The rest** is what is left of today, up to three people who need you today, and a new message, a new event, the search, Claude and **Tell Somebody**. The envelope has a dot while somebody needs you today. **Settings, General** chooses what stands beside it: the minutes to a meeting in the last ten, how many need you today, or nothing.

## Files

`G` then `P`, or **Files** in the sidebar. Every contract, quote, order, deck, sheet and document that went back and forth. It is put together on your Mac from the names of the files, without an agent, and nothing is fetched before you open it. So the cover of a file is drawn by its kind, and is no picture of what is in it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/files-dark.webp">
    <img src="docs/images/screens/files-light.webp" width="860" alt="Files by client: a shelf for each client with drawn covers, and the chosen file with its older versions at the right">
  </picture>
</p>

- **By client** has a shelf for each client from A to Z, those with a star first. **By date** has the newest first. **List** has a line for each, and a press on the name of a column sorts by it.
- **Versions.** *Print agreement v1*, *Print agreement v2* and *Print agreement signed* are one document, with the newest on top. A file that somebody only passed on once more is no new version. Invoices, receipts, minutes and the like stand each for itself, and orders that come one after the other lie in one pile.
- **Look.** Press a file, and beside the others stands more about it: who sent it, its older versions, **Open** and **Show the mail**. Press it twice, and it opens at once in Quick Look.
- **Kinds.** The buttons at the top show only contracts, quotes and invoices, orders, decks, sheets or documents, and only what came from them or from you.
- **Find.** The field on the page looks through names, senders and clients. The search in the toolbar finds mail, and looks inside the files as well.
- Whoever is no client stands under **Everyone else**. What came with newsletters is left out, and so are files between you and your own colleagues, unless a client was on the mail.

After you add an account, the names of files in old mail come last, so the page fills up while the app gets your mail.

## Search anything

Press `/` or the field at the top right, and type. A panel under the field finds mail, people, clients, files, recorded calls and meetings at once, and marks the words where they stand. The list behind it shows all mail with the words, as it always did.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/search-dark.webp">
    <img src="docs/images/screens/search-light.webp" width="560" alt="The search for the word store: mail, files, a call and a meeting under each other, with the word marked">
  </picture>
</p>

- **Order.** Mail comes first. Somebody's name, or that of a client, brings those to the top.
- **Inside.** It looks into the words of attached files, into what was said in a call and its summary, and into the place, notes and guests of a meeting. A line from a call says who said it and when, and opens the call there.
- **Keys.** The arrow keys choose and Return opens. Tab goes from one kind to the next. Return without a choice leaves you with all mail that has the words, and Escape ends the search.
- **Before you type** it offers what you have opened or searched for last. Those words are kept in the settings on your Mac.
- `from:`, `with:` and the like are for mail alone. Meetings are found from three months ago to six weeks ahead, because the app keeps no others.

It runs on your Mac without an agent. Only the older mail that is not there yet is searched at your mail service, as before.

## How you write

Press **Learn how I write** in the panel, or **Learn from Sent Mail** in **Settings, Claude and ChatGPT**. Claude, or ChatGPT if you ask there, reads up to 40 mails that you have sent and makes notes: how you greet and close, how long and how formal you are, and what you never do. It looks at them before every draft.

**Show Notes** in the settings opens them. They are plain text that you can change. As soon as you do they are yours, and Claude leaves them alone until you press **Learn Again**. They stay in `style.json` in the folder with the mail. An agent cannot put addresses, links or long numbers into them, because they work on every later draft.

## Your calendar

The slider at the top of the sidebar goes from **Mail** to **Calendar** and back, and so does `G` then `C`. The calendar button in the toolbar, or `Shift+Cmd+D`, slides **My Day** in and out beside your mail. Press **Connect** once for each Google account. Google asks in your browser, and after that everything happens in the app. It needs the key from [Set it up](#set-it-up), with the Google Calendar API turned on.

- **Look around.** The arrow keys go to the week before and after, `T` to today, `D` and `W` change between a day and a week. The small month in the sidebar goes to any day, and the list under it turns each of your calendars on and off.
- **My Day.** Today, or any day with the arrows at its top, with your own calendars and without those of colleagues. It stays open or closed as you left it.
- **Colleagues.** **Add a Colleague** under **People** opens a list of the people at your company. Tick one and their week lies over yours at once, in the colour of the tick. Take the tick away and it goes. Type a name, a role or a whole address to find somebody, also at another company. The arrow keys and Return do the same. You see what they share with you, which can be only that they are busy.
- **Everyone at your company.** At first the list has the colleagues that your mail and your meetings know. **Show Everyone** at its foot brings the rest, with roles and photos, from the directory of your Google Workspace. Google asks you once in your browser. It needs the People API from [Set it up](#set-it-up), and a company that lets apps see its directory. The list is looked up again once a day and stays in `staff.json` in the folder with the mail. No agent gets it. Disconnecting the calendar deletes it.
- **New event.** Double click an hour, pull over several, press the plus in the toolbar, press `N`, or `Shift+Cmd+E` from anywhere. Type it in one line, such as *Final sizes with Laura Webb, Tue 2pm for 45 min*. What the card has understood stands under the line, where you can change it. A light block in the calendar shows where the event will stand, and goes along with what you type. With guests it becomes an invite: the card shows when each of them is busy, and other times when everybody is free. **More Options** has the calendar, repeats, place and notes.
- **Names in the line.** Somebody's whole name or address makes them a guest. A first name only offers the people who have it, and you press the right one, so nobody gets an invite because of a name in a title.
- **From a mail.** `E` invites the people of the open conversation, with its subject as the title.
- **Drag a mail onto an hour.** Pull it from the list to **My Day**, which opens when you come near the right edge of the window, or hold it over **Calendar** in the slider for a moment to get to the week. Drop it, and choose: **Block** puts half an hour for it into your calendar, called like the mail, without guests and with **Undo**. **Invite** opens the card with everybody who is on the mail, and nothing goes out before you save it.
- **Hold the times you offer.** In **Settings, Calendar**, turn on holds and allow them for each sending account you want to use. When you offer several times by email, Postie checks the connected calendars on your Mac. It adds *Time held* to the sending account’s approved primary calendar for each confirmed free slot. The event has no guests, subject from the email or recipient details. If a calendar is unavailable, Postie skips unverified slots. When someone picks a time, the others are released. **Invite** opens the meeting for you to review. A hold you edit stays under your control.
- **Answer.** Click an event for its card: when it is, who comes, and **Going**, **Maybe** or **Not going** in green, orange and red. Press the faces to see everybody with what they have said. Join the call from there, with or without [recording](#calls) it, and change or remove the event with the signs at the top. An invite that you answer in the mail is answered in the calendar too. The number on the slider is how many wait for your answer.
- **Move.** Pull an event to another hour or day, or its lower edge to make it longer or shorter. It goes by quarters of an hour, and Escape puts it back. With guests the app asks first, because they get an email, and for an event that repeats it asks which of them you mean. Without, it moves at once, and **Undo** brings it back. `Cmd+Z` in the calendar does so too, also later, and each further press takes back the change before that. An event of somebody else stays where it is, and the app says who can move it.
- **Right click.** On an event: join its call or copy the link, answer, write to its guests, show the mail with them, have the panel get you ready, copy the details, change, move, duplicate or remove it. A mail opens for you to send, and nobody is invited to a copy before you save it. On a free hour: a new event there, or **Block** it for focus, which puts an event without guests into your calendar at once, with **Undo** beside it.
- **Reminders.** 10 minutes before a meeting, or as **Settings, Calendar** says.

Google sends the invites, changes and cancellations to your guests. Whatever goes to others goes when you press the button, and not before.

**Events that repeat.** Move, change or delete one of them, and the app asks which you mean before anything goes out: **Only This One**, **This and All Later**, or **All of Them**. The same question says how often it repeats and how many guests get an email. It offers only what makes sense: the Friday of a meeting on every weekday cannot take the others to Saturday, and what somebody else has made cannot be divided. **Repeats** under **More Options** on the card changes how often it comes back, from that day on.

- **This and All Later** ends the old series before that day and begins a new one on it, because Google keeps it so. What is over stays as it was. The guests get two emails, and the new series gets a Meet link of its own. If you changed the time, they are asked again.
- **All of Them** changes those that are over as well. Those that you had changed on their own follow, and those that you had taken out stay out.
- `Cmd+Z` in the calendar takes back a change of a series, and brings back what you have deleted. With guests the app asks first, because they get another email. Single events that were changed on their own do not get that back. If somebody has changed the series in the meantime, it stays as it is.
- If the connection breaks between the two steps, the app puts the later ones back by itself.

The app looks for news every 5 minutes, and at once when you choose **Check for Mail** (`Shift+Cmd+N`) in the menu File. It keeps a copy from 3 months ago to 6 weeks ahead in `agenda.json` in the folder with the mail, so your week is there without a network too. A failed refresh leaves your events visible and marks availability as unknown. If a save is interrupted, use the reopened event card to check Google for the original invitation before retrying. It can see and change events, see the list of your calendars, and see when others are busy. It cannot delete a calendar or share one.

Only Google works so far. Invites from Microsoft and others still come and are answered by mail.

## Your brief

Press `B`, the sun beside **New Message**, or **View, Your Brief**. It greets you, says in two lines how the day stands, and shows the next meeting and the four who wait for your answer. All of it is drawn by the app. The sky fills the window, and the sidebar and the toolbar float on it. What you read stands on a plain sheet, which is as tall as what is on it. Press `B` or Escape to go back to your mail.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/brief-dark.webp">
    <img src="docs/images/screens/brief-light.webp" width="800" alt="The sheet of the brief, without the sky behind it: the next meeting with what waits from its people, three who wait for an answer and one promise that is due today">
  </picture>
</p>

- **The sun** stands where your day is now, on a way from your first hour to your last. Drag it, press a meeting, or use the arrow keys, and the page shows that hour: its light, its weather and the meeting that is next from there. `T` or **Back to now** brings it back.
- **The weather** is real. Clouds, rain, snow, fog, wind and lightning come and go as the forecast for your city says, and the button at the top right says what comes next. It goes by the city that the clock of your Mac is set to. **Settings, Brief** takes another one, or turns it off. If you have chosen less motion in the settings of macOS, nothing moves by itself.
- **The meeting** shows the newest mail with its people, which of them waits for you, and its notes. The names in blue open the mail. **Join call** is there from an hour before.
- **Waiting for you** are the first four of Needs You, those who are in your next meeting before the others. **Reply** opens an answer, and **See draft** unfolds one that is written already.
- **Gone quiet** has up to two clients who usually write far more often. See [Clients](#clients).
- **You promised** has what you said you would do by today, such as *I'll send you the last page by Friday*. It is found in your sent mail of the last 30 days, on your Mac. Press the ring when it is done, or **Tomorrow** to put it off: the row goes, and nothing else on the page moves. A promise without a day comes up after two days, a late one stays for two weeks, and one goes by itself when you send a file or write that it is done in the same conversation. What you promised on a call is there too, from its summary: a press on it opens the transcript at that moment, and the play button starts there. A tick here and a tick on the page of the call are the same one. Where its mail is written already, **Read the email** opens that, and **Choose the file** goes to the page of the call. Where a mail says it again, it stands here once. A promise to send something goes by itself when a later mail to somebody who was on the call has it, as a file or in a sentence such as *here is the last page*. The others you tick off yourself. If the morning sort is on, Claude reads what you sent as well and corrects this list.
- **Get me ready** asks in [the panel](#the-panel), which opens beside the brief, where things stand with the people of the meeting. It goes to whichever of Claude and ChatGPT the panel shows, with the addresses and the time, and that one reads your mail with them. A right click on an event has it too.

**When the day is over.** After the hour at which your day ends, and with nothing left in the calendar, the brief says how it went: your meetings, the mails you sent, the promises you kept, who still waits for you and how tomorrow begins. A word at the foot of the window offers it once a day. **Settings, Brief** turns that off.

**When the week is over.** On Friday from three in the afternoon, with nothing left in the calendar of that day, the brief says how the week went: with which companies and people you spent your time and for how long, how many mails you sent and how soon you usually answered beside the week before, the promises you kept and those that are still open, and what is in your calendar on Monday. A press on a company opens its page. **View, Your Week** shows it on any other day, as far as the week has come. A meeting with a client counts for the client, also when your colleagues are there. All of it is worked out on your Mac, without an agent.

**The card over a meeting.** When a meeting with others begins, a small card comes to the top right of your screen and stays over other apps. It has what is to be settled, which you tick off, and a line for what you agreed. **Write the follow-up** makes a mail to the others from both and opens it. You read it, change it and send it. When the call is [recorded](#calls), the card has only what is to be settled, because the recorder has the notes and writes the recap mail. What you had typed on the card before stays there. The card asks macOS to stay out of shared screens, but not every app that shares one keeps to that. Turn it off under **Settings, Calendar**.

**Claude can prepare it.** Turn on **Claude prepares your meetings** there, or press **Let Claude prepare this**. It is off at first. From 45 minutes before a meeting, and when you open the brief, Claude then gets the title, time, place, notes and guests of that one meeting, and reads your mail with them. It says where things stand, what they wait for, what you promised and what to settle, each with the mail that says so. That goes to Anthropic without you asking each time, and counts towards your Claude account. Claude can search and read mail for this, and all that it can write is that note, in `brief.json` in the folder with the mail. Turning it off deletes the file.

The forecast comes from [Open-Meteo.com](https://open-meteo.com/), free for personal use and under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). It gets the name of your city, and its place rounded to about a kilometre, every half hour while the brief is open. It gets nothing about you or your mail. Whoever makes a product of this app needs a plan from them.

## The look

Everything floats: the sidebar, the buttons, and the list, the mail, the calendar and the panel on sheets of their own. Behind them is the light of the hour, in the colours that the sky of your brief has then, only paler. In a dark window it is a dark sky.

Since macOS 26 what floats is the glass of macOS itself, by [Apple's rules for it](https://developer.apple.com/design/human-interface-guidelines/materials): the buttons and the search field at the top, the cards that open from something, and the short words at the foot of the window. Your mail and your calendar are content, so they stay on plain sheets. The button that hides the sidebar has no ground of its own, because the sidebar is glass already. The words at the foot come up out of the edge of the window as a drop with a breath of blue in it, **Undo** leaves them as a blue drop of its own, and a second word runs into the first. The search flows out of its button in the same way, and the buttons beside it make room. What it finds hangs under it on glass of its own. On the dark sky of the brief the buttons turn dark with light signs, and the sky goes on behind the panel. If you have chosen less motion or less transparency in the settings of macOS, both are left out.

The toolbar has three groups: **New Message** and your brief, what you do with the open mail, and **My Day** with **Ask Claude**. The middle one is there only while a mail is open. In a narrow window it keeps **Reply** and **Archive**, and the rest is under **More**. What answers the newest mail stands only there. An older mail of the conversation has its own buttons.

The Inbox and the other mailboxes have headings for today, yesterday and earlier. A row shows one line of the mail, and **Settings, Appearance** has more. The parts of the sidebar, **Work**, **Mailboxes** and **Accounts**, fold when you press their names, and stay as you left them.

**Archive** is the first button of a row under the pointer. **Mark as Spam** is in the menus only, beside **Block Sender**, because Google counts every mail of a conversation that is marked and tells the administrator of a company about many of them.

The star in the window for writing words your mail with Claude or ChatGPT. Say how it should sound, or press **Fix mistakes**, **Reword**, **Shorter**, **Warmer** or **Formal**. It changes the words that you have picked, or all that you have written, and in an empty window it writes what you ask for. While it works, soft rainbow colours move across the words that it is changing. They stand still with Reduce Motion, and with Increase Contrast the words are only dimmed. New words are marked, **Yours** and **New** compare both texts, and nothing is saved or sent until you press **Use new**. **Undo** brings your own words back. The helper sees your text, the subject, the mail that you answer and the notes about how you write, and has no tools to look for more. While both are off, the star in an answer asks a model on this Mac instead.

The window for writing shows only what every mail needs. **Aa** shows and hides the row with fonts, lists and colours, and the next window opens as you left it. **More** has a picture for the text, your templates, a nudge and **Delete Draft**. In an answer it also turns a reply to one person into one to everybody, or back, and keeps your text. The arrow on a name in To, Cc or Bcc shows the address. **Send**, **Attach Files** and the looks of the text are in the menu bar too.

A mail that is to leave later waits as soon as you change something in it, and gets its time again when you close the window. **More**, **Cancel Scheduled Sending** makes it a draft again.

Subscriptions has one button beside each sender, which does what helps most. Press the sender for the rest, such as **Auto-Read**, which keeps their mail in the Inbox and marks it as read, and **Block**.

The settings have three groups: the app itself, your mail, and your day with the brief, the calendar, calls and Claude.

**Settings, Appearance, Style** has three looks. **Sky** is this one. **Classic** goes from edge to edge with lines between, as Mailwoot does. **Paper** lays only the open mail on a sheet. If you had Classic before, the first start of this version changes it to Sky once. What you choose after that stays.

## Your free times

Turn on **Let agents see when you are free** in the settings. Then ask *Suggest times to meet*, or *Set up a meeting* to have Claude fill in the invite. With a Google calendar connected it uses that one. Without, it uses the calendars that the Calendar app of your Mac shows, and macOS asks you first.

The agent gets gaps such as *Monday 09:00-10:30* within the hours that you set, and no titles, places or people. It can name guests, and then the gaps are when they are free too, as far as you may see their calendars. What is marked as free or declined does not count.

An invite that Claude has filled in opens as a card that says so. Look at the time and the guests, then send it yourself. There is no call with which Claude could send it.

## The morning sort

Turn on **Claude sorts Needs You every morning** in the settings. It is off at first, because mail goes to Anthropic then without you asking each time, and it counts towards your Claude account. It runs once a day after the hour that you choose, when the app is open and the Mac is awake, and only when there is something new. If it does not work it tries twice more that day.

It also reads the mail that you sent in the last 7 days, once each, and notes what you promised in it. So your own words go to Anthropic then as well.

**Answers that wait for you.** With **It also drafts answers to the easy ones** Claude writes up to 8 answers a day in your voice, to people in Needs You where it is clear what to say. The brief says how many there are, and **Read answer** unfolds one, so you read, fix and send. On the page of Needs You they say *Review and send*. Claude does not decide anything for you: it does not agree, refuse or promise, and where only you know a time, a price or a fact it leaves a gap in square brackets. It leaves alone what waits for a decision, anything about money, contracts, law, health, staff or a complaint, and conversations that have a draft. The app itself refuses an answer to a machine, to a newsletter and to a sender who could not be confirmed.

Nobody watches then, so Claude gets less: it can look, sort and note promises, and nothing else. With the other two switches it can also write those answers, and up to 5 nudges a day, as drafts. They go only to whom the conversation was with, and nothing leaves before you press Send.

## Ask Claude

The panel runs the [Claude Code](https://claude.com/claude-code) on your Mac, with the account that you are signed in to there, so what you ask counts towards that account. Install it and sign in once in Terminal with `claude auth login`.

**Claude and ChatGPT** in the settings says which account that is, for which organisation and on which plan, and copies the command with which you use another one. That account has nothing to do with your mail accounts.

- It gets the tools in the table above and nothing else: no files, no commands, no web, and none of the settings, hooks or other servers that you have in Claude Code. If a later version of Claude Code brings another tool along, the panel stops before anything is asked.
- A number such as `#123` in an answer opens that conversation.
- Escape stops an answer. Return asks, and Option+Return begins a new line.
- The panel forgets what was said when the app ends. Claude Code keeps a record of its conversations, with the mail that was read in them, under `~/.claude/projects`, and deletes those after 30 days unless you have set another time.

### ChatGPT

The slider at the top of the panel goes from Claude to ChatGPT and back. Each has a conversation, a model and an account of its own, and neither knows what you said to the other. ChatGPT is off until you press **Turn On ChatGPT** there, or turn on **Let ChatGPT answer in the panel too** in the settings, because what it reads goes to OpenAI.

It runs the [Codex](https://developers.openai.com/codex) on your Mac. Install it and sign in once in Terminal with `codex login`.

- It has the same tools as Claude and the same limits: it cannot send or delete.
- Codex is made for work on code and brings much more along: a command line, files, the web and helpers of its own. The panel switches all of that off by the list that Codex gives of itself, and describes the model to it as one without tools. What it could still run could change nothing on your Mac. If Codex uses anything but the tools for your mail, the panel ends the answer at once and says so. A Codex that does not give such a list is asked nothing.
- None of your settings, rules, hooks or other servers in Codex come along. One thing does: what you have written for all your projects in `~/.codex/AGENTS.md`, which Codex always reads. It can change how ChatGPT talks, and nothing about what it can reach.
- Codex keeps a record of its conversations, with the mail that was read in them, under `~/.codex/sessions`.
- The morning sort is done by Claude, whichever of them the panel shows.

## Set it up

You need a Mac with Apple silicon, macOS 14 or newer, [Rust](https://rustup.rs) and Apple's command line tools (`xcode-select --install`).

1. Build and install it. The first time takes some minutes.

   ```sh
   tools/mac/local.sh
   ```

   It goes to `~/Applications/Postie.app`. It has its own mail, settings and keys, so it can stand beside the original. If you built it when it was called Mailwoot Agent, this takes its place and your mail and settings stay.

   Another name: write it into `mac/NAME` and run the script again. Another icon: put your own in place of `mac/IconLight.icns` and `mac/IconDark.icns`, which `tools/mac/own-icon.py` draws.

   The icon in the Dock is light on a light Mac and dark on a dark one while the app runs. **Settings, Appearance, App Icon** keeps it at one of them. While the app is closed macOS shows the one that fitted when you built it.

   The part that turns [calls](#calls) into words is built with Swift 6 from Apple's command line tools, and fetches a package from GitHub for it. If that does not work, the script says so, and calls are only recorded as sound.

   macOS knows a home-built app by its exact build, so after a new one it may ask again about the Keychain, the calendars, the microphone, the sound of other apps and Accessibility. A certificate of your own ends that: in Keychain Access choose Certificate Assistant, **Create a Certificate**, name it `Postie Local`, and take *Self Signed Root* and *Code Signing*. Then install once with `MAC_SIGNER="Postie Local" tools/mac/local.sh`, and updates carry the same signature.

2. For Gmail, make your own key at Google, because the original's key is not in the code. In the [Google Cloud console](https://console.cloud.google.com), make a project, turn on the **Gmail API** and the **Google Calendar API**, and the **People API** if you want to pick from everyone at your company. Then make an OAuth client of the type **Desktop app** under Google Auth platform, Clients. Press **Download JSON** when it is made, and put the file at

   ```
   ~/Library/Application Support/local.bengineer.mailwoot/google.json
   ```

   Google also asks who the app is for. This decides how long you stay signed in:

   - For an address of your own Google Workspace, choose **Internal**.
   - For a `gmail.com` address, or one of another organisation, choose **External**, and press **Publish app** before you sign in. Google wants a home page, a privacy policy and their domain under Branding first. For Postie they are on the branch `gh-pages`, which GitHub shows at [the-original-bengineer.github.io/postie](https://the-original-bengineer.github.io/postie/). For a copy of your own, put them on yours. While it says *Testing*, Google ends the sign-in after 7 days. Google then warns that it has not checked this app. That is right, because the app is yours, and you can go on.

   If you signed in while it said *Testing*, publish it and sign in once more. An organisation can also block apps that it does not know, and then its administrator has to allow this one.

   Microsoft works the same way with `microsoft.json`, which holds `{"client_id":"..."}`. iCloud, Yahoo, Fastmail and other IMAP mail need no key.

3. Open the app and add an account. Then press **Calendar** at the top of the sidebar and connect it.

4. Press `Shift+Cmd+K` and **Turn On**. The same switch is in **Settings, Claude and ChatGPT**. The panel works from here on. For ChatGPT go to its side of the panel and turn it on there.

5. If you also want your mail in the Claude app, press **Copy Setup** in those settings. In the Claude desktop app, open Settings, Developer, Edit Config. Paste the setup there, or add its `mailwoot` part to the `mcpServers` that you have. Start Claude again. For Claude Code:

   ```sh
   claude mcp add mailwoot -- "$HOME/Applications/Postie.app/Contents/MacOS/email" --agent
   ```

Then ask, for example: *What needs a reply from me this week? Write drafts for the easy ones.*

## Try it with invented mail first

```sh
cargo run --release -p email-mac -- --sample ~/mailwoot-sample --count 20000
cargo run --release -p email-mac -- --data ~/mailwoot-sample
```

**Copy Setup** in that window leads to the invented mail. Searching, reading and organising work there. Drafts of answers do not, because the headers of the mail that is answered come from a mail service, and there is none.

## Files in the mail

A picture that stands in the text of a mail is no attachment, whatever its sender calls it. Many services send the logos of a quoted signature along as attachments, and here they stay in the quote. Mail that came before this was so is put right once, in the background.

## How it works

`agent/` has all of it but the last step: `tools.rs` is what an agent is told, `talk.rs` speaks MCP with it, `door.rs` is the socket into the app, `desk.rs` does the work, `needs.rs` works out Needs You and Follow Up, `slots.rs` lays your answers between your meetings, `begun.rs` keeps what you have begun to write there and in Follow Up, `rest.rs` says why a conversation needs nothing, `promises.rs` finds what you said you would do, with `calls/promised.rs` for what you said on calls, `holds.rs` remembers which times you offered, `chase.rs` follows the mails for which you want a nudge, `agreed.rs` keeps what you settled with a client, `style.rs` keeps the notes about how you write, `free.rs` finds the gaps in a calendar, `morning.rs` says when the morning sort is due, `claude.rs` runs Claude Code, `codex.rs` runs Codex, and `answer.rs` reads what they write. `brief.rs` keeps what Claude found out about a meeting. `mac/src/agents.rs` carries out changes the way a click does, `mac/src/claude.rs` is the panel with `answer.rs` and `start.rs` for what stands in it, and `mac/src/diary.rs` reads the calendars of macOS. The code keeps the name of the original, and `tools/mac/named.sh` puts the one in `mac/NAME` in its place when the app is built, so newer versions of the original still fit. The trait `App` in `agent/src/lib.rs` is the whole list of what is possible.

`agenda/` is the calendar without its looks: `line.rs` speaks with Google, `book.rs` keeps what it said, `work.rs` does both on a thread of its own, `grid.rs` says where each event stands, and `said.rs` reads the line of a new one. In `mac/src`, `planner.rs` joins it to the window, `week.rs` draws the week, `today.rs` is My Day and `side.rs` its place beside the mail, `switch.rs` is the slider, `shelf.rs` and `month.rs` stand under it, `card.rs` is the card of one event, and `plan.rs` the one that makes and invites.

The brief is three files in `agenda/` that know nothing of a window: `day.rs` has its words, `sky.rs` its colours and the way of the sun, and `weather.rs` reads the forecast. In `mac/src`, `brief.rs` is the page, `sky.rs` puts the sky together from layers that macOS moves, `weather.rs` asks for the forecast, and `meeting.rs` is the card over a call.

```sh
cargo test -p agent -p agenda
```

This needs no Mac. It runs an agent against the real engine with invented mail, and the calendar against an invented Google.

## Newer versions of the original

```sh
git remote add upstream https://github.com/blackshrub/mailwoot   # once
git config merge.ours.driver true                                # once, so that the README of this version stays
git fetch upstream && git merge upstream/main
cargo test -p agent && tools/mac/local.sh
```

## Updates of Postie itself

An app that `tools/mac/local.sh` installed keeps itself up to date. It looks at the branch `main` of the place that the code was cloned from, fetches what is new and builds it on your Mac, in the background and with little of its power. When that is done, **Restart to Update** stands at the foot of the sidebar, in the menu of the app and in **Settings, General, Updates**, which also lists what is new. **Check for Updates** in the menu of the app looks at once.

- Without a press the new version takes over when you quit, or while the window has been closed for a while. If one is ready just when you open the app, it takes over then. Turn off **Install updates automatically** and the app looks only when you ask it to.
- The app that you have stays in its place until a new one is built, has its signature checked and has started once. When a build fails, the settings say so and show the log. The same code is then tried again after six hours, when you press **Check Now**, or when there is something newer.
- It builds in a folder of its own, `~/Library/Caches/local.bengineer.mailwoot/build`, and never reads or changes your copy of the code. The first build takes some minutes, and the folder some gigabytes. You can delete it at any time.
- An app that you built with changes in no commit, or with commits that are not on `main`, is not replaced. The settings say so.
- What is on `main` runs on your Mac. Whoever can write there can change your app, so keep that to yourself.
- After an update macOS may ask about the Keychain and the calendars again, as after each new build. If you installed with `MAC_SIGNER`, updates carry the same signature.

## Hand it out

`tools/mac/staff.sh` makes an installer for people who have no Rust and no terminal: they open `Postie.dmg`, drag Postie into Applications and sign in with Google. **Restart to Update** then fetches finished versions instead of building them. The script runs on your Mac, takes the very version that you have installed, and publishes nothing.

`tools/mac/staff.sh look` shows how it will be, without any account. The real one needs, once:

1. A membership in the [Apple Developer Program](https://developer.apple.com/programs/enroll/), and with it a certificate of the kind **Developer ID Application** in Keychain Access. Without that macOS stops people from opening the app.
2. The sign-in for Apple's check of each version: `xcrun notarytool store-credentials postie`. It asks for your Apple account, the number of your team and an [app-specific password](https://support.apple.com/102654).
3. The Google file from [Set it up](#set-it-up) as `google.json` in the folder `Postie for staff` in your home folder. It goes into the app. With the audience **Internal** everybody in your Google Workspace can sign in, nobody else can, and Google does not have to check the app. An administrator may have to turn on **Trust internal apps** under Security, API controls.

Then run `tools/mac/staff.sh`. It leaves three files in that folder: `Postie.dmg` to install from, a zip and `update.json`. People get them when you put them where the app looks, which is the newest release of the place that the code came from. The script opens the page for it. Another place goes into `updates.txt` in the same folder, before you make the first one.

- This Postie has a name of its own for macOS and keeps its mail apart, so it can stand on the same Mac as the one that you build.
- Everybody signs in to their own mail, and to their own Claude or ChatGPT if they want the panel. Nothing of yours is in the app but the Google client.
- It needs a Mac with an M-series chip and macOS 14 or newer.
- Keep the certificate. An app takes a new version only with the same signature.

## Licence

GPL-3.0, like the original. You can use and change it as you like. Whoever gets a copy of the app from you also has to get its source under the same licence.
