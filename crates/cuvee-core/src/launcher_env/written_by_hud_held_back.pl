#!/usr/bin/perl
sub setup_wine_environment()
{
    CXBottle::set_environment($cxconfig, "Bottle environment variables");
    # Cuvee: a game double-clicked in CrossOver runs inside its launcher app, which macOS started without
    # Cuvee: the bottle's variables, so those read only at start, such as ROSETTA_ADVERTISE_AVX, are lost.
    # Cuvee: the app is opened again with them, once; Menu Helper never passes the marker on to the game.
    $cuvee::open //= "/usr/bin/open"; # Cuvee
    $cuvee::read_process //= \&cuvee::read_process; # Cuvee
    if ($opt_enable_alt_loader) { # Cuvee
        my $section = $cxconfig->get_section("EnvironmentVariables"); # Cuvee
        my @names = defined $section ? @{$section->get_field_list()} : (); # Cuvee
        # Cuvee: Metal reads its MTL_ variables as the app starts; passed here, the HUD's open its shader cache
        # Cuvee: before Cuvee's library can raise its limit. The game still gets them, and the library starts the HUD then.
        @names = grep { !/^MTL_HUD_/ } @names; # Cuvee
        my ($path, $env) = $cuvee::read_process->(getppid()); # Cuvee
        if (@names and $env and @$env and $path =~ m%^(.+\.app)/Contents/MacOS/Menu Helper(?: arm64)?$%) { # Cuvee
            my $app = $1; # Cuvee
            my %had = map { /^([^=]*)=(.*)$/s ? ("$1", "$2") : () } @$env; # Cuvee
            if (!exists $had{CUVEE_LAUNCHER_REOPENED} and grep { !exists $had{$_} or $had{$_} ne ($ENV{$_} // "") } @names) { # Cuvee
                my @set = map { ("--env", "$_=" . ($ENV{$_} // "")) } @names; # Cuvee
                # Cuvee: open passes its own environment on to the app too, so they leave it until open returns.
                delete local @ENV{grep { /^MTL_HUD_/ } keys %ENV}; # Cuvee
                exit 0 if system($cuvee::open, "-n", @set, "--env", "CUVEE_LAUNCHER_REOPENED=1", $app) == 0; # Cuvee
            } # Cuvee
        } # Cuvee
    } # Cuvee
    sub cuvee::read_process { # Cuvee
        my ($pid) = @_; # Cuvee
        my $sys_sysctl = 202; # Cuvee: SYS___sysctl, in macOS's sys/syscall.h
        my $ctl_kern = 1; # Cuvee: CTL_KERN, in sys/sysctl.h
        my $kern_procargs2 = 49; # Cuvee: KERN_PROCARGS2: argc, then the path, arguments and environment a process started with
        my $mib = pack("i3", $ctl_kern, $kern_procargs2, $pid); # Cuvee
        my $size = pack("Q", 0); # Cuvee
        return if syscall($sys_sysctl, $mib, 3, 0, $size, 0, 0) != 0; # Cuvee
        my $buffer = "\0" x unpack("Q", $size); # Cuvee
        return if syscall($sys_sysctl, $mib, 3, $buffer, $size, 0, 0) != 0; # Cuvee
        return cuvee::parse_process(substr($buffer, 0, unpack("Q", $size))); # Cuvee
    } # Cuvee
    sub cuvee::parse_process { # Cuvee
        my ($buffer) = @_; # Cuvee
        return if length($buffer) < 4; # Cuvee
        my $argc = unpack("i", $buffer); # Cuvee
        return unless substr($buffer, 4) =~ /^([^\0]+)\0+(.*)$/s; # Cuvee
        my ($path, $rest) = ($1, $2); # Cuvee
        my @strings = split(/\0/, $rest, -1); # Cuvee
        return if $argc < 0 or @strings < $argc; # Cuvee
        splice @strings, 0, $argc; # Cuvee
        my @env; # Cuvee
        for (@strings) { last if $_ eq ""; push @env, $_; } # Cuvee
        return ($path, \@env); # Cuvee
    } # Cuvee
}
my $cmd = "wine";
exec $cmd, @wine_args, @args
