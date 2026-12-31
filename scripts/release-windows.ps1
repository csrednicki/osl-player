# Keep the original Windows entry point for existing build commands.
param([string] $Tag)

& "$PSScriptRoot/release.ps1" -Tag $Tag
