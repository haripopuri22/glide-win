# How Windows' speech engine hears the wake phrase (src/voice/wake.rs).
#
# Speaks each case with every installed Windows voice into a WAV file, and
# runs the in-process engine over it with glide's grammar: the wake phrases
# and the decoys, each alone or followed by more speech. Prints what each
# utterance matched and the engine's confidence. A case marked "wake" should
# match a wake phrase; every other case should match a decoy or nothing.
#
#   powershell -NoProfile -File tests\desktop\wake_probe.ps1
#
# Synthetic voices only: how it hears a person is for a person to try.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech

# Kept in step with WAKE_PHRASES and DECOYS in src/voice/wake.rs.
$wakePhrases = @("hey glide")
$decoys = @("okay glide", "hey clyde", "hey slide", "hey guide", "okay guide", "hey guys", "hey ride",
    "the glide", "a glide", "glider", "hey", "okay", "hey line", "hey light")
$leastConfidence = 0.5

$ssml = '<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="en-US">{0}</speak>'
$cases = @(
    @{ Name = "wake + request"; Wake = $true; Say = 'Hey glide, open Notepad.' },
    @{ Name = "wake + typing"; Wake = $true; Say = 'Hey glide, type hello world.' },
    @{ Name = "hey, pause, glide"; Wake = $true; Say = 'Hey, <break time="250ms"/> glide, open Notepad.' },
    @{ Name = "wake, pause, request"; Wake = $true; Say = 'Hey glide. <break time="1200ms"/> Open Notepad.' },
    @{ Name = "pause in request"; Wake = $true; Say = 'Hey glide, open Notepad <break time="700ms"/> and type hello world.' },
    @{ Name = "no wake phrase"; Wake = $false; Say = 'Open Notepad and type hello world.' },
    @{ Name = "hey there"; Wake = $false; Say = 'Hey there, how was your weekend?' },
    @{ Name = "okay so"; Wake = $false; Say = 'Okay so the plan is to ship it on Friday.' },
    @{ Name = "glider"; Wake = $false; Say = 'The glider will glide over the hill.' },
    @{ Name = "hey, slide"; Wake = $false; Say = 'Hey, slide the window to the left.' },
    @{ Name = "hey Clyde"; Wake = $false; Say = 'Hey Clyde, are you coming tonight?' },
    @{ Name = "glide path"; Wake = $false; Say = 'We are on the glide path to landing.' },
    @{ Name = "okay, guide"; Wake = $false; Say = 'Okay, guide me through this.' }
)

# A folder of its own, removed at the end.
$work = Join-Path $env:TEMP ("glide-wake-probe-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $work | Out-Null
$culture = [System.Globalization.CultureInfo]::GetCultureInfo("en-US")
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono)

function New-WakeEngine {
    $engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine $culture
    $engine.EndSilenceTimeout = [TimeSpan]::FromMilliseconds(800)
    $engine.EndSilenceTimeoutAmbiguous = [TimeSpan]::FromMilliseconds(800)
    foreach ($more in $true, $false) {
        $phrases = New-Object System.Speech.Recognition.Choices
        $phrases.Add([string[]]($wakePhrases + $decoys))
        $builder = New-Object System.Speech.Recognition.GrammarBuilder
        $builder.Culture = $culture
        $builder.Append($phrases)
        if ($more) { $builder.AppendWildcard() }
        $engine.LoadGrammar((New-Object System.Speech.Recognition.Grammar $builder))
    }
    $engine
}

$tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
$wrong = 0
foreach ($voice in ($tts.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name })) {
    $tts.SelectVoice($voice)
    foreach ($case in $cases) {
        $wav = Join-Path $work "case.wav"
        $tts.SetOutputToWaveFile($wav, $format)
        $tts.SpeakSsml(($ssml -f $case.Say))
        $tts.SetOutputToNull()
        $engine = New-WakeEngine
        $engine.SetInputToWaveFile($wav)
        $heard = @()
        $woke = $false
        while ($true) {
            try { $result = $engine.Recognize() } catch { break }
            if ($null -eq $result) { break }
            $phrase = $result.Text -replace '\s*\.\.\.$', ''
            if ($wakePhrases -contains $phrase -and $result.Confidence -ge $leastConfidence) { $woke = $true }
            $heard += ("'{0}' {1:N2}" -f $result.Text, $result.Confidence)
        }
        $engine.Dispose()
        $ok = $woke -eq $case.Wake
        if (-not $ok) { $wrong++ }
        "{0,-4} {1,-24} {2,-22} {3}" -f $(if ($ok) { "ok" } else { "MISS" }), $voice, $case.Name, ($(if ($heard) { $heard -join ' | ' } else { '(nothing)' }))
    }
}
Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
"$wrong wrong"
