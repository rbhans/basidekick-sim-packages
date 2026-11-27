BASidekick Bench
A building with no window, for an AI agent to work.

One program and nothing else to install. It runs offline, with no account.


INSTALL

  macOS and Linux:   ./install.sh
                     It copies basidekick-bench to ~/.local/bin.

  Windows:           Put this folder where you want it. Double-click
                     "Open BASidekick Bench" for the page in your browser, or
                     run basidekick-bench.exe from PowerShell or a terminal.
                     It is unsigned: if SmartScreen stops it, choose More
                     info, then Run anyway.

To update, install the new download over the old one. To remove it, delete
the one program. It keeps nothing anywhere but the folders you run it in.


USE

  basidekick-bench app             everything below, from a page in your
                                   browser: pick a model and run it, read
                                   the reports, and get the settings for
                                   your own agent. The page is served to
                                   this computer only, and Ctrl-C closes it

  basidekick-bench --help          everything it does

  A building for your own agent. Put this in an MCP client's settings, and
  the client starts the program itself:

      { "command": "basidekick-bench", "args": ["open", "small-office"] }

  A local model in the seat. This needs Ollama (https://ollama.com) running
  and a model that can call tools:

      basidekick-bench open small-office --model <model>
      basidekick-bench run too-cold --model <model>

  A model through every case of every task, the same way each time:

      basidekick-bench trials <model>

  trials.md, beside this file, is that procedure and what its numbers mean.

  A report as one page to keep or send:

      basidekick-bench report --html report.html trials/<model>


WHERE THINGS GO

  bench-results/     in the folder you ran it from: one file for each run
  trials/<model>/    in the folder you ran it from: one file for each run,
                     a log of what the model said, and report.json

  Started from "Open BASidekick Bench" on Windows, that folder is this
  one. `basidekick-bench app --folder <folder>` keeps them somewhere else.

  Delete either folder to start again. Run trials again after stopping it
  and it carries on where it was.


The buildings are simulated and the tasks have not been reviewed by a
controls technician. A good result here does not mean a model is safe on a
real building.

Source, licences and the full documentation:
https://github.com/rbhans/basidekick-sim-packages
