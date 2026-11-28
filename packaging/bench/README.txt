BASidekick Bench
A building with no window, for an AI agent to work.

One program and nothing else to install. It runs offline, with no account,
unless you point it at a hosted model yourself.


INSTALL

  macOS and Linux:   Open a terminal (the Terminal app on a Mac). Type sh
                     and a space, drag install.sh from this folder into the
                     window, and press Return.
                     It copies basidekick-bench to ~/.local/bin and adds a
                     "BASidekick Bench" to double-click. On macOS that is in
                     the Applications folder inside your home folder (in
                     Finder: Go, Home, then Applications), not the main
                     Applications folder, and the installer shows it to you.
                     On Linux it is among your applications.

  Windows:           Put this folder where you want it. Double-click
                     "Open BASidekick Bench" for the page in your browser, or
                     run basidekick-bench.exe from PowerShell or a terminal.
                     It is unsigned: if SmartScreen stops it, choose More
                     info, then Run anyway.

To update, install the new download over the old one: your results are kept
somewhere else (see WHERE THINGS GO). To remove it, delete the program and
the thing you double-click. It keeps nothing anywhere but its results.


OPEN IT

  Double-click "BASidekick Bench" (macOS, Linux) or "Open BASidekick Bench"
  (Windows). A page opens in your browser with three parts:

  Run a model        Say where the model is, pick it, and run one task or
                     the whole of the trials.
                       On this computer: a model that Ollama, LM Studio,
                       llama.cpp, Jan or any other server is running. The
                       page finds the ones that are running. With none,
                       Ollama (https://ollama.com) is the quickest to set
                       up. Nothing is sent anywhere.
                       At a hosted service: pick OpenAI, Anthropic, Google
                       or OpenRouter, or give another server's address, and
                       paste your key. The service bills you for each run.
                       The key is kept in memory until the program is closed
                       and is sent to that service and nowhere else.
  Reports            How often each model got it right, whether every time,
                     whether it did harm, and every run behind the numbers.
  Your own agent     The Bench is an MCP server. This gives the settings that
                     hand a building to any app that takes MCP servers:
                     Claude Code, Claude Desktop, Cursor, LM Studio, Jan and
                     others.

  A text window opens with it. That window is the program: leave it open
  while you use the page, and close it to close the Bench.


USE IT FROM A TERMINAL

  basidekick-bench app             the page in your browser, from a
                                   terminal. It is served to this computer
                                   only, and Ctrl-C closes it

  basidekick-bench --help          everything it does

  A building for your own agent. Put this in an MCP client's settings, and
  the client starts the program itself:

      { "command": "basidekick-bench", "args": ["open", "small-office"] }

  A local model in the seat. It has to be one that can call tools, and
  something has to be serving it. With Ollama (https://ollama.com):

      basidekick-bench open small-office --model <model>
      basidekick-bench run too-cold --model <model>

  With any other server, by its name (lmstudio, llamacpp, jan, vllm) or its
  address:

      basidekick-bench run too-cold --model <model> --api lmstudio
      basidekick-bench run too-cold --model <model> --api http://localhost:8080/v1

  A hosted model in the seat. This needs the service's key in its usual
  environment variable, and the service bills each run:

      basidekick-bench run too-cold --model <model> --api openai

  The services it knows are openai, anthropic, gemini and openrouter. An
  address does for any other server that takes OpenAI's chat completions
  requests.

  A model through every case of every task, the same way each time:

      basidekick-bench trials <model>

  trials.md, beside this file, is that procedure and what its numbers mean.

  A report as one page to keep or send:

      basidekick-bench report --html report.html trials/<model>


WHERE THINGS GO

  Opened by a double-click, everything is kept in the "BASidekick Bench"
  folder in your home folder. Run from a terminal, it is kept in the folder
  you ran it from, or the one `basidekick-bench app --folder <folder>` names.

  bench-results/     one file for each single run
  trials/<model>/    one file for each run of the trials, a log of what the
                     model said, and report.json

  Delete either folder to start again. Run trials again after stopping it
  and it carries on where it was.


The buildings are simulated and the tasks have not been reviewed by a
controls technician. A good result here does not mean a model is safe on a
real building.

Source, licences and the full documentation:
https://github.com/rbhans/basidekick-sim-packages
