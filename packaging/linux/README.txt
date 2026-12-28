BACKBONE

Backbone looks at your computer, picks AI models that fit it, downloads them and
runs them here: one that writes text, one that reads pictures and one that makes
them. There is no cloud service and no account.


START

In a terminal, in this folder:

    ./backbone start

It shows the models for your computer and the size of the download, and asks
before it starts. The models can be many gigabytes. Smaller ones are offered too.
Then your browser opens a page for chat and pictures. Ctrl+C stops Backbone.

To add it to your menu, without sudo:

    ./backbone install

It goes into ~/.local/lib/backbone. In a terminal it is then `backbone`, or
~/.local/bin/backbone where that is not found.

You need an Intel or AMD processor and Ubuntu 22.04, Debian 12 or a system as new
as these (glibc 2.34). Making pictures needs Ubuntu 24.04 or Debian 13 (glibc
2.38). The programs that run the models also need libgomp and OpenSSL 3. Backbone
says what is missing before it downloads a model.


REMOVE

    ~/.local/bin/backbone uninstall

It asks whether the models should go too. Agents that you made stay in
~/.local/share/backbone.


OTHER COMMANDS

    ./backbone            shows what fits your computer, and why
    ./backbone check      tries everything and writes a report
    ./backbone --help     shows all commands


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
