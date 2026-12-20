# Deploy the committed site together with the latest stable F-Droid repository.
$ErrorActionPreference = "Stop"
gh workflow run pages.yml --repo Chlebqowy/naron --ref main
if ($LASTEXITCODE -ne 0) { throw "Could not start the GitHub Pages deployment" }
Write-Host "Deployment queued. Check https://github.com/Chlebqowy/naron/actions/workflows/pages.yml"
