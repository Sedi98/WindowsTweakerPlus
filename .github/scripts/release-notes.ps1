# Builds release notes from Conventional Commit subjects between the previous tag and the given tag.
# Usage: release-notes.ps1 -Tag v0.2.0 -OutFile notes.md [-Repo owner/name]
param(
    [Parameter(Mandatory)] [string] $Tag,
    [Parameter(Mandatory)] [string] $OutFile,
    [string] $Repo = ""
)

$prev = git describe --tags --abbrev=0 --match "v*" "$Tag^" 2>$null
if ($LASTEXITCODE -ne 0) { $prev = $null }
$range = if ($prev) { "$prev..$Tag" } else { $Tag }

# One line per commit: "<short hash>|<subject>"
$commits = git log $range --no-merges --pretty=format:"%h|%s" | Where-Object { $_ }

$sections = [ordered]@{
    breaking = @{ title = "Breaking changes";   items = @() }
    feat     = @{ title = "New features";       items = @() }
    fix      = @{ title = "Bug fixes";          items = @() }
    perf     = @{ title = "Performance";        items = @() }
    refactor = @{ title = "Code changes";       items = @() }
    docs     = @{ title = "Documentation";      items = @() }
    other    = @{ title = "Maintenance";        items = @() }
}
$map = @{
    feat = "feat"; fix = "fix"; perf = "perf"; refactor = "refactor"; docs = "docs"
    style = "other"; ci = "other"; build = "other"; chore = "other"; test = "other"; revert = "other"
}

foreach ($line in $commits) {
    $hash, $subject = $line -split "\|", 2
    if ($subject -match '^(?<type>\w+)(\((?<scope>[^)]+)\))?(?<bang>!)?:\s*(?<text>.+)$') {
        $type = $Matches.type.ToLower()
        $text = $Matches.text
        if ($Matches.scope) { $text = "**$($Matches.scope):** $text" }
        $key = if ($map.ContainsKey($type)) { $map[$type] } else { "other" }
        $entry = "- $text ($hash)"
        if ($Matches.bang) { $sections.breaking.items += $entry } else { $sections[$key].items += $entry }
    }
    else {
        $sections.other.items += "- $subject ($hash)"
    }
}

$out = @("## What's changed", "")
foreach ($s in $sections.Values) {
    if ($s.items.Count -gt 0) {
        $out += "### $($s.title)"
        $out += $s.items
        $out += ""
    }
}
if ($commits.Count -eq 0) { $out += "No changes recorded."; $out += "" }

if ($Repo -and $prev) {
    $out += "**Full changelog:** https://github.com/$Repo/compare/$prev...$Tag"
}
$out += ""
$out += '> The binary is not code-signed, so Windows SmartScreen may warn about it. Verify the download with the attached `.sha256` file.'

Set-Content -Path $OutFile -Value $out -Encoding utf8
