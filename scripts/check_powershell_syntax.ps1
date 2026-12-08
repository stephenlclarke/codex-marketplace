param(
    [Parameter(Mandatory = $true)]
    [string]$Path
)

$ErrorActionPreference = 'Stop'
$tokens = $null
$parseErrors = $null

try {
    $null = [System.Management.Automation.Language.Parser]::ParseFile(
        $Path, [ref]$tokens, [ref]$parseErrors
    )
} catch {
    exit 1
}

if ($parseErrors.Count -gt 0) {
    exit 1
}

exit 0
