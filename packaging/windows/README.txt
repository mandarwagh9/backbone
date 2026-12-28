BACKBONE

Backbone looks at your computer, picks AI models that fit it, downloads them and
runs them here: one that writes text, one that reads pictures and one that makes
them. There is no cloud service and no account.


START

  1. Unpack the zip file: right-click it and choose "Extract All".
  2. Double-click "backbone".
     Windows may say that it protected your PC, because this version is not
     signed. Click "More info", then "Run anyway".
  3. Press Enter to add Backbone to the Start menu. It then shows the models for
     your computer and the size of the download, and asks before it starts. The
     models can be many gigabytes. Smaller ones are offered too.
  4. Your browser opens a page for chat and pictures. Keep the Backbone window
     open while you use it. Closing it stops Backbone.

Next time, open Backbone from the Start menu. The unpacked folder can be deleted.

You need Windows 10 or 11 on an Intel or AMD processor.


REMOVE

Settings, Apps, Installed apps, Backbone, Uninstall. It asks whether the models
should go too. Agents that you made stay in %LOCALAPPDATA%\Backbone.


IN A TERMINAL

Open a terminal in this folder (right-click, "Open in Terminal"):

    .\backbone.exe            shows what fits your computer, and why
    .\backbone.exe check      tries everything and writes a report
    .\backbone.exe --help     shows all commands


WHAT IT DOES ON YOUR COMPUTER

It reads the names and memory sizes of your processor and graphics card, and the
free space on your drive. It downloads models from Hugging Face and the programs
that run them from GitHub, and checks each file. It sends nothing else.


LICENCE

Backbone is source-available, and free for noncommercial use: personal projects,
study, schools, charities, public research and government. Any other use needs a
paid licence. The texts are in the folder LICENCES, and

    https://github.com/mandarwagh9/backbone/blob/main/COMMERCIAL.md

says how to get one. The parts under Apache-2.0 may be used by anyone.

THIRD-PARTY-NOTICES.txt and RUST-LIBRARY-NOTICES.html have the licences of the
libraries inside Backbone.
