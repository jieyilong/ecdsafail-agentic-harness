# ECDSAFail Open Autoresearch Notes

This repository collects notes, autoresearch harness setups, agentic scaffolds, prompts, scripts, methodologies, and lessons learned from contributors to the ECDSAFail challenge leaderboard.

The goal is to make it easy for contributors to share their research workflows in a structured way, so the key techniques can be summarized and highlighted in the Open Research section of the Shor autoresearch paper.

## How To Contribute

1. Fork this repository.
2. Create a folder under `autoresearch-harness/` using your leaderboard name.

   Example:

   ```text
   autoresearch-harness/your-leaderboard-name/
   ```

3. Put your notes, harness setup, scaffold, prompts, scripts, configs, and any relevant documentation inside that folder.
4. Open a pull request back to this repository.

Please use one folder per contributor/team.

## Suggested Folder Structure

Here is the suggested folder structure just for reference. Please feel free to change it as you see fit:

```text
your-leaderboard-name/
  README.md
  prompts/
  scripts/
  harness/
  configs/
  notes/
  results/
```

At minimum, please include a `README.md` inside your folder describing what you are sharing.

## Suggested Contributor README Template

Again, this is just the suggested template for reference. Please feel free to use your own template:


```markdown
# <Leaderboard Name>

## Attribution

Name or handle to use in the paper:

Preferred attribution style:

## Overview

Briefly describe your agentic research setup and overall methodology for the ECDSAFail challenge.

## Harness Setup

Describe your local or distributed harness, including:

- orchestration loop
- evaluator / benchmark runner
- search or optimization strategy
- logging and result tracking
- hardware used, if relevant

## Agentic Scaffold

Describe how your agents were structured:

- single-agent or multi-agent setup
- roles / subagents
- planning loop
- review loop
- memory or notes system
- failure recovery strategy

## Prompts

Include prompts or prompt templates if you are comfortable sharing them.

## Scripts And Tools

Describe or include useful scripts, automation, dashboards, notebooks, or helper tools.

## Methodology

Explain what worked, what did not work, and how you decided which ideas to keep exploring.

## Key Techniques

List the most important techniques or insights that helped your ECDSAFail leaderboard result.

## Reproducibility Notes

Include anything needed to reproduce or understand your setup.

## Redactions

Mention anything intentionally omitted, such as private credentials, hostnames, or sensitive infrastructure details.
```

## What To Share

Useful contributions include:

- autoresearch harness setup
- agentic scaffold
- prompts and prompt templates
- scripts and automation
- eval loops
- search methodology
- result tracking
- failure analysis
- notes on what worked and what did not
- high-level architecture diagrams
- reproducibility tips

## Please Do Not Commit Secrets

Do not include:

- API keys
- private SSH keys
- passwords
- private hostnames or IPs, unless you intentionally want them public
- credentials
- proprietary code you cannot share
- logs containing secrets

Please redact sensitive details before opening a PR.

## Attribution

By submitting a pull request, you are indicating that the submitted material can be used to summarize and discuss your methodology in the Shor autoresearch paper.

If you want a specific attribution format, or if you prefer partial anonymity, please say so clearly in your folder's `README.md`.


Thank you for contributing.
