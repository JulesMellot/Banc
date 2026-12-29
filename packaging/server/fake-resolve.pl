#!/usr/bin/perl
# What Banc knows of the way DaVinci Resolve collaborates, for
# collaboration-test.sh (docs/resolve-behavior.md, "Several people in one
# project"). It goes to the shared library, listens on the first free port from
# 50059, writes there the address that PostgreSQL sees and its port, and
# connects to everyone it finds. One failure closes the project, as in Resolve.
# Usage: fake-resolve.pl <name>, with the password in PGPASSWORD
use strict;
use warnings;
use IO::Select;
use IO::Socket::INET;

my $name = shift or die "no name\n";
# The agent looks for a program of this name.
$0 = 'resolve';
$| = 1;
$SIG{PIPE} = 'IGNORE';

sub library {
    my $query = shift;
    open my $psql, '-|', 'psql', '-X', '-q', '-A', '-t', '-w', '-F', ' ',
        '-v', 'ON_ERROR_STOP=1', '-h', '127.0.0.2', '-U', 'banc', '-d', 'banc', '-c', $query
        or return;
    my @lines = <$psql>;
    return close($psql) ? \@lines : undef;
}

sub close_project {
    print "close project: $_[0]\n";
    exit 1;
}

my $tries = 0;
until (library('SELECT 1')) {
    close_project('no library') if ++$tries > 40;
    sleep 1;
}
print "library open\n";
# Someone chooses the project.
sleep 4;

my ($listener, $port);
for my $candidate (50059 .. 50314) {
    $listener = IO::Socket::INET->new(
        LocalAddr => '0.0.0.0', LocalPort => $candidate,
        Listen => 16, ReuseAddr => 1, Proto => 'tcp',
    );
    if ($listener) { $port = $candidate; last; }
}
close_project('no port') unless $listener;
library("INSERT INTO collaborators VALUES ('$name', inet_client_addr(), $port)")
    or close_project('the library refuses');
print "listening on $port\n";

my $select = IO::Select->new($listener);
# Who is behind each connection we made, and until when an answer is awaited.
my (%linked, %peer, %awaited);

sub hear {
    my ($socket, $text) = @_;
    my $other = $peer{fileno $socket};
    if (defined $other && $awaited{$other}) {
        # It says who it is: an address must lead to its own machine.
        my ($found) = $text =~ /^I am (\S+)$/m;
        close_project("$other answers '$text'") unless ($found || '') eq $other;
        delete $awaited{$other};
        print "connected to $other on ", $socket->peerhost, ' port ', $socket->peerport, "\n";
    }
    print "heard $1\n" while $text =~ /^still (\S+)$/mg;
}

while (1) {
    my $rows = library('SELECT name, host(address), port FROM collaborators') || [];
    for my $row (@$rows) {
        chomp $row;
        my ($other, $address, $there) = split / /, $row;
        next if $other eq $name || $linked{$other};
        my $socket = IO::Socket::INET->new(
            PeerAddr => $address, PeerPort => $there, Proto => 'tcp', Timeout => 5,
        ) or close_project("failed connecting to $other on $address port $there");
        $linked{$other} = $socket;
        $peer{fileno $socket} = $other;
        $awaited{$other} = time + 15;
        $select->add($socket);
    }
    for my $other (keys %awaited) {
        close_project("$other does not answer") if time > $awaited{$other};
    }
    syswrite $_, "still $name\n" for values %linked;
    my $until = time + 1;
    while (time < $until) {
        for my $socket ($select->can_read(0.2)) {
            if ($socket == $listener) {
                my $guest = $listener->accept or next;
                print "called from ", $guest->peerhost, "\n";
                syswrite $guest, "I am $name\n";
                $select->add($guest);
                next;
            }
            my $text = '';
            if (sysread $socket, $text, 4096) {
                hear($socket, $text);
                next;
            }
            $select->remove($socket);
            my $gone = delete $peer{fileno $socket};
            if (defined $gone) {
                close_project("$gone is not there") if $awaited{$gone};
                delete $linked{$gone};
                library("DELETE FROM collaborators WHERE name = '$gone'");
                print "$gone left\n";
            }
            close $socket;
        }
    }
}
