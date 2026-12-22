# Sturdy+

A small pomodoro timer for Mac and Windows with a desktop pet that gets
hostile when you open distracting apps. No account and no internet connection
needed.

## Download for Mac

Get the `.dmg` file from the
[Releases page](https://github.com/2kiton/SturdyPlus/releases). You need macOS 14
or later, on a Mac with an Apple or Intel chip.

1. Open the .dmg and drag **Sturdy+** onto the **Applications** shortcut.
2. Open Sturdy+ from Applications. macOS will block it. Click **Done** (or
   **OK**).
3. Open **System Settings > Privacy & Security** and scroll down to the
   message about Sturdy+. Click **Open Anyway**, click **Open Anyway** again
   if another box appears, then confirm with your password or Touch ID.

You only need to do this once per download. macOS blocks the app because it
hasn't been checked by Apple, which needs a paid developer account. If the
message isn't in System Settings, try to open the app again and it comes back.

## Download for Windows

Get a `.zip` file from the
[Releases page](https://github.com/2kiton/SturdyPlus/releases). You need
Windows 10 or 11. There are two, one for each kind of chip:

- **`...-windows-x64.zip`** for most PCs, with an Intel or AMD chip.
- **`...-windows-arm64.zip`** for PCs with an ARM chip, such as Snapdragon.

To check which you have, open **Settings > System > About** and look at
**System type**: it says "x64-based processor" or "ARM-based processor".

1. Right-click the .zip and choose **Extract All…**. Click **Browse…**, pick
   somewhere to keep Sturdy+, such as your Documents folder, and click
   **Extract**. This makes a **Sturdy+** folder there.
2. Open **Sturdy+.exe** in that folder. If Windows says it protected your PC,
   click **More info**, then **Run anyway**.

Windows warns about it because the program isn't signed, which costs money
every year. To find Sturdy+ more easily next time, right-click
**Sturdy+.exe** and choose **Pin to Start**.

## Using the timer

Press **Start** to begin a 25-minute focus session. A 5-minute break follows
each one, with a 15-minute break after every fourth. You can change all of
these in Settings.

The countdown also shows in the menu bar. Closing the window doesn't stop the
timer: click the countdown to bring the window back, control the timer or quit.

On Windows, the countdown is a small icon next to the clock. Click it to bring
the window back, or right-click it to control the timer or quit. Windows 11
hides new icons there at first: click the **^** arrow next to them to find
it, and drag it onto the taskbar to keep it in view.

## The pet

The pet wanders around your screen and has opinions. You can drag it
somewhere else, but it will sweat and struggle.

Before you start a focus session, you can put the pet away or let it out with
the **Hide Pet** button in the timer window, or in the menu bar countdown. Once
the session starts, the button is greyed out: the pet stays out until your
break is over, even if you pause.

When you open an app on its list during a focus session, it shouts
"LOCK TF IN!!!", runs to the app's close button and quits the app. Switch to
something else before it gets there and it gives up.

> **Warning:** if the app doesn't quit within 1.5 seconds, for example because
> it asks "Save changes?", it is force-quit and **unsaved work in it is lost**.
> Only list apps you don't mind losing that way.

The list starts with Discord, Steam and Snapchat (Discord and Steam on
Windows). Apps that aren't on it, such as web browsers, are always left alone.

## Stats

Choose **Stats…** in the menu bar countdown to see how much you focused on each
day of the week, how many sessions you finished and your daily average. Use the
arrows to look back at earlier weeks, or hover over a bar for the details. On
Windows, click **Stats** in the timer window.

Only time with the focus timer running counts, not pauses or breaks. Your
history stays on your computer.

## Settings

Open **Settings…** from the menu bar countdown, or press Cmd+, while the app
is in front. On Windows, click **Settings** in the timer window. Changes are
saved as you make them.

- **Timer:** change the lengths, start the next phase automatically, or turn
  off the sound.
- **Show the pet while waiting:** turn this off to keep the pet away until you
  start a focus session.
- **Chase apps:** choose whether the pet chases apps only during focus
  sessions or whenever it is out.
- **Distracting apps:** click **Add App…** to add one. Use an app's switch to
  pause chasing it, or **Remove** to take it off the list.

### Use your own pet picture

Under **Pet**, drop a picture onto the preview box or click **Choose…**. PNG,
JPEG, WebP and GIF pictures up to 20 MB work, and animated GIFs play.

- Pictures with a see-through background look best.
- Set **Picture faces** to the way your picture faces, so the pet looks where
  it walks.
- **Use Default** brings the original pet back.

## Uninstalling

Quit Sturdy+ and drag it from Applications to the Bin. To delete your settings
and focus history too, choose **Go > Go to Folder…** in Finder, enter
`~/Library/Application Support`, and delete the **Sturdy+** folder.

On Windows, right-click the icon next to the clock and choose **Quit
Sturdy+**, then delete the Sturdy+ folder you extracted. To delete your
settings and focus history too, type `%APPDATA%` into File Explorer's address
bar, press Enter, and delete the **Sturdy+** folder there.
